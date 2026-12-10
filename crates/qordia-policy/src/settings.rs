//! What one level of policy sets. Each setting is read by its name, on its own, so that a value
//! that cannot be read leaves the others as they are.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use qordia_core::Limit;
use qordia_manifest::{Issue, Issues, LocalMode};
use qordia_modules::ModuleId;
use qordia_types::policy_settings::{Kind, MACHINE_ONLY, SETTINGS};
use semver::VersionReq;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use url::Url;
use x509_cert::Certificate;
use x509_cert::der::Decode;

use crate::error::{Level, PolicyError};
use crate::jws::SigningKey;
use crate::prefix::Prefix;
use crate::telemetry::{AuditDestination, TelemetryMode, web};

const URL_FIX: &str =
    "give full URLs, such as https://desks.acme.example/, and end a folder with /";

/// The versions of Qordia a level allows.
#[derive(Clone, Debug)]
pub(crate) enum Versions {
    Range(VersionReq),
    /// The setting cannot be read, so it allows none.
    Unreadable,
}

/// An entry of `AllowedModules`.
#[derive(Clone, Debug)]
pub(crate) enum ModulePattern {
    /// One module.
    Id(ModuleId),
    /// `acme.*`: every module whose id starts with `acme.`.
    Under(ModuleId),
}

impl ModulePattern {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.strip_suffix(".*") {
            Some(prefix) => ModuleId::parse(prefix).map(Self::Under),
            None => ModuleId::parse(raw).map(Self::Id),
        }
    }

    /// Whether it names the module `id`.
    pub(crate) fn names(&self, id: &ModuleId) -> bool {
        match self {
            Self::Id(named) => named == id,
            Self::Under(prefix) => prefix.owns(id.as_str()),
        }
    }
}

/// What one level sets. A list it leaves out is `None`, which allows everything.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) level: Level,
    pub(crate) manifest_urls: Option<Vec<Prefix>>,
    pub(crate) signing_keys: Vec<SigningKey>,
    pub(crate) require_signed: bool,
    pub(crate) runtime: Option<Versions>,
    pub(crate) dev_tools: bool,
    pub(crate) modules: Option<Vec<ModulePattern>>,
    pub(crate) registries: Option<Vec<Prefix>>,
    pub(crate) require_integrity: bool,
    /// The most a desk may keep on disk.
    pub(crate) local_mode: LocalMode,
    pub(crate) state_services: Option<Vec<Prefix>>,
    /// Certificates, as DER, that the runtime trusts as roots. Only the computer's policy sets
    /// them, as it does `client_issuers`.
    pub(crate) custom_cas: Vec<Vec<u8>>,
    /// Parts of the names of the issuers whose client certificates the runtime may present.
    pub(crate) client_issuers: Vec<String>,
    /// How long a desk keeps working without hearing from its identity provider, in minutes.
    pub(crate) offline_grace: Option<u32>,
    pub(crate) telemetry_mode: Option<TelemetryMode>,
    /// Only the computer's policy sets these three, as it does `custom_cas`.
    pub(crate) telemetry_endpoint: Option<Url>,
    pub(crate) audit_destinations: Vec<AuditDestination>,
    pub(crate) crash_report_url: Option<Url>,
}

impl Settings {
    /// The settings `level` sets in `policy`, a JSON object.
    pub(crate) fn read(
        level: Level,
        policy: &Value,
        issues: &mut Issues,
    ) -> Result<Self, PolicyError> {
        let Value::Object(map) = policy else {
            let reason = "it is not a JSON object of settings".to_owned();
            return Err(PolicyError::Unreadable { level, reason });
        };
        let mut reader = Reader { level, map, issues };
        let keys_fix = "paste the line `qordia manifest keygen` prints";
        let modules_fix = "give module ids, such as acme.audit, or prefixes, such as acme.*";
        let ca_fix = "paste the certificate's base64, the body of its PEM file, on one line";
        let issuer_fix = "give a part of the issuer's name, such as Acme Issuing CA";
        let sink_fix = "give a URL such as syslog+tls://siem.acme.example:6514";
        let settings = Self {
            level,
            manifest_urls: reader.list("AllowedManifestUrls", Prefix::parse, URL_FIX),
            signing_keys: reader
                .list("ManifestSigningKeys", SigningKey::parse, keys_fix)
                .unwrap_or_default(),
            require_signed: reader.flag("RequireSignedManifest", true),
            runtime: reader.versions(),
            dev_tools: reader.flag("DevToolsEnabled", false),
            modules: reader.list("AllowedModules", ModulePattern::parse, modules_fix),
            registries: reader.list("AllowedModuleRegistries", Prefix::parse, URL_FIX),
            require_integrity: reader.flag("RequireModuleIntegrity", true),
            local_mode: reader
                .choice(
                    "StateLocalMode",
                    (LocalMode::Memory, "memory"),
                    "cache or memory",
                )
                .unwrap_or(LocalMode::Cache),
            state_services: reader.list("AllowedStateServices", Prefix::parse, URL_FIX),
            custom_cas: reader.list("CustomCAs", der, ca_fix).unwrap_or_default(),
            client_issuers: reader
                .list("ClientCertificateIssuers", issuer, issuer_fix)
                .unwrap_or_default(),
            offline_grace: reader.minutes("OfflineGraceMinutes"),
            telemetry_mode: reader.choice(
                "TelemetryMode",
                (TelemetryMode::Off, "off"),
                "off, heartbeat, metrics or full",
            ),
            telemetry_endpoint: reader.web("TelemetryEndpoint"),
            audit_destinations: reader.destinations(sink_fix),
            crash_report_url: reader.web("CrashReportUrl"),
        };
        Ok(settings)
    }

    /// Reports the names `level` sets in `policy` that Qordia does not have, as many as there is
    /// room for.
    pub(crate) fn report_unknown(level: Level, policy: &Value, issues: &mut Issues) {
        if let Value::Object(map) = policy {
            Reader { level, map, issues }.report_unknown();
        }
    }
}

struct Reader<'a> {
    level: Level,
    map: &'a Map<String, Value>,
    issues: &'a mut Issues,
}

impl<'a> Reader<'a> {
    /// `AuditSinks`: as many as the runtime sends to.
    fn destinations(&mut self, fix: &str) -> Vec<AuditDestination> {
        let most = (
            Limit::AuditDestinations,
            "send to a collector that forwards to the rest",
        );
        self.list_of("AuditSinks", most, AuditDestination::parse, fix)
            .unwrap_or_default()
    }

    fn issue(&mut self, at: &str, problem: String, fix: &str) {
        let path = format!("{}: {at}", self.level);
        self.issues.push(Issue::new(path, problem, fix));
    }

    fn report_unknown(&mut self) {
        let map = self.map;
        let unknown = map
            .keys()
            .filter(|key| !SETTINGS.iter().any(|(name, _)| name == key));
        for key in unknown.take(Limit::ManifestIssues.max()) {
            let fix = "check its name in the ADMX file or schemas/policy.v1.json";
            self.issue(
                key,
                "Qordia has no such setting, so it is ignored".to_owned(),
                fix,
            );
        }
    }

    /// What this level sets `key` to. A setting that grants trust is the computer's alone: a
    /// user's is reported and ignored.
    fn get(&mut self, key: &str) -> Option<&'a Value> {
        let map = self.map;
        let value = map.get(key)?;
        if self.level == Level::User && MACHINE_ONLY.contains(&key) {
            let problem = "only the computer's policy may set it, so it is ignored".to_owned();
            self.issue(key, problem, "set it in the computer's policy");
            return None;
        }
        Some(value)
    }

    /// True or false. Left out, the opposite of `strictest`.
    fn flag(&mut self, key: &str, strictest: bool) -> bool {
        let raw = match self.get(key) {
            None => return !strictest,
            Some(Value::Bool(value)) => return *value,
            Some(raw) => raw,
        };
        let counts = if strictest { "enabled" } else { "disabled" };
        let problem = format!(
            "{} is not true or false, so it counts as {counts}",
            shown(raw)
        );
        self.issue(key, problem, "set it to true or false");
        strictest
    }

    /// A list, whose entries `parse` reads. One that is not a list allows nothing, and an entry
    /// that cannot be read is left out.
    fn list<T>(
        &mut self,
        key: &str,
        parse: impl Fn(&str) -> Result<T, String>,
        fix: &str,
    ) -> Option<Vec<T>> {
        let most = (
            Limit::PolicyEntries,
            "shorten it, with folders in place of their files",
        );
        self.list_of(key, most, parse, fix)
    }

    /// A list as [`Self::list`] reads it, with at most the entries of `most`'s limit: those past
    /// it are left out, which `most`'s fix says how to do without.
    fn list_of<T>(
        &mut self,
        key: &str,
        (most, shorten): (Limit, &str),
        parse: impl Fn(&str) -> Result<T, String>,
        fix: &str,
    ) -> Option<Vec<T>> {
        let Value::Array(items) = self.get(key)? else {
            self.issue(
                key,
                "it is not a list, so it allows nothing".to_owned(),
                fix,
            );
            return Some(Vec::new());
        };
        let max = most.max();
        if items.len() > max {
            let problem = format!("it has over {max} entries, and those past them are left out");
            self.issue(key, problem, shorten);
        }
        let mut kept = Vec::with_capacity(items.len().min(max));
        for (i, item) in items.iter().take(max).enumerate() {
            match entry(item).and_then(&parse) {
                Ok(value) => kept.push(value),
                Err(why) => self.issue(
                    &format!("{key}[{i}]"),
                    format!("{why}, so it is left out"),
                    fix,
                ),
            }
        }
        Some(kept)
    }

    /// A number of minutes, within the schema's bounds. One that cannot be read, or is out of
    /// them, counts as 0, the strictest.
    fn minutes(&mut self, key: &str) -> Option<u32> {
        let raw = self.get(key)?;
        let bounds = SETTINGS.iter().find_map(|(name, kind)| match kind {
            Kind::Number { min, max } if *name == key => Some(*min..=*max),
            _ => None,
        });
        debug_assert!(bounds.is_some(), "{key} is not a number");
        let bounds = bounds.unwrap_or(0..=0);
        let minutes = raw.as_u64().and_then(|minutes| u32::try_from(minutes).ok());
        let minutes = minutes.filter(|minutes| bounds.contains(minutes));
        if minutes.is_none() {
            let (min, max) = (bounds.start(), bounds.end());
            let problem = format!(
                "{} is not a number of minutes from {min} to {max}, so it counts as 0",
                shown(raw)
            );
            self.issue(key, problem, "set it to a whole number, such as 480");
        }
        Some(minutes.unwrap_or(0))
    }

    fn versions(&mut self) -> Option<Versions> {
        let key = "AllowedRuntimeVersions";
        let raw = self.get(key)?;
        let range = entry(raw)
            .ok()
            .and_then(|text| VersionReq::parse(text).ok());
        if let Some(range) = range {
            return Some(Versions::Range(range));
        }
        let problem = format!(
            "{} is not a range of versions, so no version may run",
            shown(raw)
        );
        self.issue(key, problem, "give a semver range, such as >=0.4, <0.6");
        Some(Versions::Unreadable)
    }

    /// One of the values of a choice, which `values` lists. One that cannot be read counts as
    /// `strictest`, whose name comes with it.
    fn choice<T: DeserializeOwned>(
        &mut self,
        key: &str,
        (strictest, its_name): (T, &str),
        values: &str,
    ) -> Option<T> {
        let raw = self.get(key)?;
        if let Ok(value) = serde_json::from_value(raw.clone()) {
            return Some(value);
        }
        let problem = format!("{} is not {values}, so it counts as {its_name}", shown(raw));
        self.issue(key, problem, &format!("set it to {values}"));
        Some(strictest)
    }

    /// A URL the runtime posts to. One that cannot be read is left out, so nothing goes there.
    fn web(&mut self, key: &str) -> Option<Url> {
        let raw = self.get(key)?;
        match entry(raw).and_then(web) {
            Ok(url) => Some(url),
            Err(why) => {
                let fix = "give an https URL, such as https://otel.acme.example:4318/";
                self.issue(key, format!("{why}, so nothing is sent there"), fix);
                None
            }
        }
    }
}

/// A certificate given as the base64 of its DER.
fn der(raw: &str) -> Result<Vec<u8>, String> {
    let der = STANDARD
        .decode(raw.trim())
        .map_err(|_| "it is not base64".to_owned())?;
    Certificate::from_der(&der).map_err(|_| "it is not a certificate".to_owned())?;
    Ok(der)
}

/// A part of an issuer's name.
fn issuer(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("it is empty, which every issuer's name contains".to_owned());
    }
    Ok(raw.to_owned())
}

/// The text of a list's entry, or of a setting that holds text.
fn entry(item: &Value) -> Result<&str, String> {
    let text = item
        .as_str()
        .ok_or_else(|| format!("{} is not text", shown(item)))?;
    let max = Limit::PolicyEntryBytes.max();
    Limit::PolicyEntryBytes
        .check(text.len())
        .map_err(|_| format!("it is over {max} bytes"))?;
    Ok(text)
}

/// `value` for a message, cut short.
fn shown(value: &Value) -> String {
    Limit::ErrorMessageChars.cut(&value.to_string())
}
