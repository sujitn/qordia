//! What one level of policy sets. Each setting is read by its name, on its own, so that a value
//! that cannot be read leaves the others as they are.

use qordia_core::Limit;
use qordia_manifest::{Issue, Issues, LocalMode};
use qordia_modules::ModuleId;
use semver::VersionReq;
use serde_json::{Map, Value};

use crate::error::{Level, PolicyError};
use crate::jws::SigningKey;
use crate::prefix::Prefix;

/// Every setting of policy, as `schemas/policy.v1.json` names it.
pub const KEYS: [&str; 10] = [
    "AllowedManifestUrls",
    "ManifestSigningKeys",
    "RequireSignedManifest",
    "AllowedRuntimeVersions",
    "DevToolsEnabled",
    "AllowedModules",
    "AllowedModuleRegistries",
    "RequireModuleIntegrity",
    "StateLocalMode",
    "AllowedStateServices",
];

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
            local_mode: reader.local_mode(),
            state_services: reader.list("AllowedStateServices", Prefix::parse, URL_FIX),
        };
        // Last, so that misspelt names cannot crowd out what is wrong with the rest.
        reader.report_unknown();
        Ok(settings)
    }
}

struct Reader<'a> {
    level: Level,
    map: &'a Map<String, Value>,
    issues: &'a mut Issues,
}

impl Reader<'_> {
    fn issue(&mut self, at: &str, problem: String, fix: &str) {
        let path = format!("{}: {at}", self.level);
        self.issues.push(Issue::new(path, problem, fix));
    }

    /// Reports the names it does not know, as many as there is room for.
    fn report_unknown(&mut self) {
        let map = self.map;
        let unknown = map.keys().filter(|k| !KEYS.contains(&k.as_str()));
        for key in unknown.take(Limit::ManifestIssues.max()) {
            let fix = "check its name in the ADMX file or schemas/policy.v1.json";
            self.issue(
                key,
                "Qordia has no such setting, so it is ignored".to_owned(),
                fix,
            );
        }
    }

    /// True or false. Left out, the opposite of `strictest`.
    fn flag(&mut self, key: &str, strictest: bool) -> bool {
        let raw = match self.map.get(key) {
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
        let Value::Array(items) = self.map.get(key)? else {
            self.issue(
                key,
                "it is not a list, so it allows nothing".to_owned(),
                fix,
            );
            return Some(Vec::new());
        };
        let max = Limit::PolicyEntries.max();
        if items.len() > max {
            let problem = format!("it has over {max} entries, and those past them are left out");
            self.issue(
                key,
                problem,
                "shorten it, with folders in place of their files",
            );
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

    fn versions(&mut self) -> Option<Versions> {
        let key = "AllowedRuntimeVersions";
        let raw = self.map.get(key)?;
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

    /// Left out, `cache`, which keeps the most.
    fn local_mode(&mut self) -> LocalMode {
        let key = "StateLocalMode";
        let Some(raw) = self.map.get(key) else {
            return LocalMode::Cache;
        };
        if let Ok(mode) = serde_json::from_value(raw.clone()) {
            return mode;
        }
        let problem = format!(
            "{} is not cache or memory, so it counts as memory",
            shown(raw)
        );
        self.issue(key, problem, "set it to cache or memory");
        LocalMode::Memory
    }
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
