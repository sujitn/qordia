//! The decisions policy makes, one method each.

use qordia_manifest::{Issue, Issues, LocalMode};
use qordia_modules::{ModuleId, admits};
use qordia_types::audit_event_v1::{AuditPolicy, PolicyLevel};
use qordia_types::policy_settings::SETTINGS;
use std::time::Duration;

use semver::Version;
use url::Url;

use crate::Read;
use crate::error::{Level, PolicyError, Refusal};
use crate::jws::Signature;
use crate::settings::{Settings, Versions};
use crate::telemetry::{AuditDestination, TelemetryMode, TelemetryPolicy};

const SIGN_FIX: &str = "sign it with a key in ManifestSigningKeys (`qordia manifest sign`)";

/// Where a module comes from, for [`Policies::check_module_origin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleOrigin<'a> {
    /// One of the runtime's own modules.
    Own,
    /// A package in `node_modules`.
    Package,
    /// A folder on this computer.
    Folder,
    /// A folder served from this URL.
    Remote(&'a Url),
    /// A `.tgz` from this URL, pinned by its hash in the desk's manifest. One on this computer, a
    /// `file:` URL, is not from a registry, as a folder is not.
    Pinned(&'a Url),
}

/// The policy of every level, ready to decide.
#[derive(Clone, Debug)]
pub struct Policies {
    /// Highest first: the machine's, then the user's.
    levels: Vec<Settings>,
    issues: Vec<Issue>,
    /// The settings Qordia knows that each level sets.
    set: Vec<(Level, &'static str)>,
}

impl Policies {
    /// Reads what each level sets.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Unreadable`] when a level's policy is not a JSON object.
    pub fn parse(read: &Read) -> Result<Self, PolicyError> {
        let mut issues = Issues::default();
        let mut levels = Vec::with_capacity(2);
        let mut set = Vec::new();
        let read = [(Level::Machine, &read.machine), (Level::User, &read.user)];
        let read = read.map(|(level, policy)| policy.as_ref().map(|policy| (level, policy)));
        for (level, policy) in read.into_iter().flatten() {
            levels.push(Settings::read(level, policy, &mut issues)?);
            let known = SETTINGS.iter().map(|(name, _)| *name);
            set.extend(
                known
                    .filter(|name| policy.get(name).is_some())
                    .map(|name| (level, name)),
            );
        }
        // Last, so that misspelt names at one level cannot crowd out what is wrong at either.
        for (level, policy) in read.into_iter().flatten() {
            Settings::report_unknown(level, policy, &mut issues);
        }
        debug_assert!(levels.is_sorted_by_key(|s| s.level));
        Ok(Self {
            levels,
            issues: issues.into_vec(),
            set,
        })
    }

    /// What could not be read, each counted as its strictest value or ignored.
    #[must_use]
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// Whether any level sets a setting Qordia knows: otherwise the computer is not managed.
    #[must_use]
    pub fn is_managed(&self) -> bool {
        !self.set.is_empty()
    }

    /// What the audit record of this policy holds: the levels that set settings Qordia knows,
    /// their names, never their values, and how many could not be read.
    #[must_use]
    pub fn audit(&self) -> AuditPolicy {
        let mut levels: Vec<PolicyLevel> = (self.set.iter())
            .map(|(level, _)| match level {
                Level::Machine => PolicyLevel::Machine,
                Level::User => PolicyLevel::User,
            })
            .collect();
        levels.dedup();
        let mut settings: Vec<String> = self.set.iter().map(|(_, name)| (*name).into()).collect();
        settings.sort_unstable();
        settings.dedup();
        let issues = u64::try_from(self.issues.len()).unwrap_or(u64::MAX);
        AuditPolicy {
            levels,
            settings,
            issues: (issues > 0).then_some(issues),
        }
    }

    /// Whether this version of Qordia may run. A pre-release counts as its release.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `AllowedRuntimeVersions`.
    pub fn check_runtime(&self, version: &Version) -> Result<(), PolicyError> {
        for settings in &self.levels {
            let problem = match &settings.runtime {
                None => continue,
                Some(Versions::Range(range)) if admits(range, version) => continue,
                Some(Versions::Range(range)) => {
                    format!("it allows Qordia {range}, and this is {version}")
                }
                Some(Versions::Unreadable) => {
                    "it cannot be read, so it allows no version".to_owned()
                }
            };
            let fix = "install a version it allows, or ask IT to allow this one";
            return Err(refuse(
                settings.level,
                "AllowedRuntimeVersions",
                problem,
                fix,
            ));
        }
        Ok(())
    }

    /// Whether the desk at `url` could open at all, before anything is fetched: every level
    /// allows the place, or trusts a key that could sign it.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `AllowedManifestUrls` or `RequireSignedManifest`.
    pub fn may_open(&self, url: &Url) -> Result<(), PolicyError> {
        let unsignable = self
            .levels
            .iter()
            .find(|s| !s.allows_place(url) && s.signing_keys.is_empty());
        match unsignable {
            Some(settings) => Err(manifest_refusal(
                settings,
                url,
                "it trusts no key to sign it",
            )),
            None => Ok(()),
        }
    }

    /// Whether opening the desk at `url` takes its signature: some level does not allow the
    /// place by itself.
    #[must_use]
    pub fn wants_signature(&self, url: &Url) -> bool {
        self.levels.iter().any(|s| !s.allows_place(url))
    }

    /// Whether the desk whose manifest is `manifest`, loaded from `url` after any redirect, may
    /// open, with its `.jws` if there is one. Returns the `kid` of the key whose signature it
    /// checked, if policy wants one.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `AllowedManifestUrls` or `RequireSignedManifest`, saying what
    /// is wrong with the signature.
    pub fn check_manifest(
        &self,
        url: &Url,
        manifest: &[u8],
        signature: Option<&[u8]>,
    ) -> Result<Option<String>, PolicyError> {
        let signature = signature.map(|jws| Signature::parse(jws, manifest));
        let mut checked = None;
        for settings in self.levels.iter().filter(|s| !s.allows_place(url)) {
            let signed = match &signature {
                None => Err("it is not signed".to_owned()),
                Some(Err(why)) => Err(format!("its signature cannot be used: {why}")),
                Some(Ok(signature)) => settings.trusts(signature, url).map(|()| &signature.kid),
            };
            match signed {
                Ok(kid) => checked = Some(kid.clone()),
                Err(why) => return Err(manifest_refusal(settings, url, &why)),
            }
        }
        Ok(checked)
    }

    /// Whether a desk started with `--dev` gets its inspector and reloads modules.
    #[must_use]
    pub fn dev(&self, requested: bool) -> bool {
        requested && self.levels.iter().all(|s| s.dev_tools)
    }

    /// The most a desk may keep on disk, of what it `wants`.
    #[must_use]
    pub fn local_mode(&self, wants: LocalMode) -> LocalMode {
        let memory = self
            .levels
            .iter()
            .any(|s| s.local_mode == LocalMode::Memory);
        if memory { LocalMode::Memory } else { wants }
    }

    /// Whether a desk may keep layouts and state in the state service at `url`.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `AllowedStateServices`.
    pub fn check_state_service(&self, url: &Url) -> Result<(), PolicyError> {
        let key = "AllowedStateServices";
        for settings in &self.levels {
            if !allows(settings.state_services.as_deref(), url) {
                let problem = format!("it does not allow the state service at {url}");
                return Err(refuse(settings.level, key, problem, "ask IT to allow it"));
            }
        }
        Ok(())
    }

    /// Whether a module may load from where it comes from.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `RequireModuleIntegrity` or `AllowedModuleRegistries`.
    pub fn check_module_origin(&self, origin: ModuleOrigin<'_>) -> Result<(), PolicyError> {
        let (pinned, url) = match origin {
            ModuleOrigin::Own => (true, None),
            ModuleOrigin::Package | ModuleOrigin::Folder => (false, None),
            ModuleOrigin::Remote(url) => (false, Some(url)),
            ModuleOrigin::Pinned(url) => (true, (url.scheme() != "file").then_some(url)),
        };
        for settings in &self.levels {
            if settings.require_integrity && !pinned {
                let problem = "it runs only modules pinned by an integrity hash".to_owned();
                let fix = "give the module's .tgz and its integrity in the desk's manifest";
                return Err(refuse(
                    settings.level,
                    "RequireModuleIntegrity",
                    problem,
                    fix,
                ));
            }
            if let Some(url) = url.filter(|url| !allows(settings.registries.as_deref(), url)) {
                let problem = format!("it does not allow modules from {url}");
                return Err(refuse(
                    settings.level,
                    "AllowedModuleRegistries",
                    problem,
                    "ask IT to allow it",
                ));
            }
        }
        Ok(())
    }

    /// The certificates, as DER, that the runtime's own requests trust beside the computer's:
    /// `CustomCAs`, which only the computer's policy sets.
    #[must_use]
    pub fn custom_cas(&self) -> Vec<&[u8]> {
        let cas = self.levels.iter().flat_map(|s| &s.custom_cas);
        cas.map(Vec::as_slice).collect()
    }

    /// Parts of the names of the issuers whose client certificates the runtime may present:
    /// `ClientCertificateIssuers`, which only the computer's policy sets. Empty: it presents none.
    #[must_use]
    pub fn client_certificate_issuers(&self) -> Vec<&str> {
        let issuers = self.levels.iter().flat_map(|s| &s.client_issuers);
        issuers.map(String::as_str).collect()
    }

    /// The telemetry the runtime sends, or `None` for none: as much as the lowest
    /// `TelemetryMode` any level sets, to the computer's `TelemetryEndpoint`.
    #[must_use]
    pub fn telemetry(&self) -> Option<TelemetryPolicy> {
        let mode = self.levels.iter().filter_map(|s| s.telemetry_mode).min()?;
        let endpoint = self
            .levels
            .iter()
            .find_map(|s| s.telemetry_endpoint.clone())?;
        (mode != TelemetryMode::Off).then_some(TelemetryPolicy { mode, endpoint })
    }

    /// Where audit records go beside the audit file: `AuditSinks`, which only the computer's
    /// policy sets.
    #[must_use]
    pub fn audit_destinations(&self) -> Vec<&AuditDestination> {
        self.levels
            .iter()
            .flat_map(|s| &s.audit_destinations)
            .collect()
    }

    /// Where crash reports go: `CrashReportUrl`, which only the computer's policy sets.
    #[must_use]
    pub fn crash_report_url(&self) -> Option<&Url> {
        self.levels.iter().find_map(|s| s.crash_report_url.as_ref())
    }

    /// How long a desk keeps working when it cannot reach its identity provider: the
    /// shortest any level sets, or `None` for no limit.
    #[must_use]
    pub fn offline_grace(&self) -> Option<Duration> {
        let minutes = self.levels.iter().filter_map(|s| s.offline_grace).min()?;
        Some(Duration::from_mins(u64::from(minutes)))
    }

    /// Whether the module `id` may run.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Refused`] by `AllowedModules`.
    pub fn check_module(&self, id: &ModuleId) -> Result<(), PolicyError> {
        for settings in &self.levels {
            let Some(patterns) = &settings.modules else {
                continue;
            };
            if !patterns.iter().any(|pattern| pattern.names(id)) {
                let problem = format!("it does not allow the module {}", id.as_str());
                return Err(refuse(
                    settings.level,
                    "AllowedModules",
                    problem,
                    "ask IT to allow it",
                ));
            }
        }
        Ok(())
    }
}

impl Settings {
    /// Whether the place alone lets the desk at `url` open, with no signature.
    fn allows_place(&self, url: &Url) -> bool {
        !self.require_signed && allows(self.manifest_urls.as_deref(), url)
    }

    /// Whether this level trusts the desk's `signature`: by a key it trusts, for the place the
    /// desk loaded from, over the manifest's bytes.
    fn trusts(&self, signature: &Signature, url: &Url) -> Result<(), String> {
        let mut keys = self
            .signing_keys
            .iter()
            .filter(|k| k.kid == signature.kid)
            .peekable();
        if keys.peek().is_none() {
            return Err(format!(
                "it is signed with the key {}, which it does not trust",
                signature.kid
            ));
        }
        if !signature.place.matches(url) {
            return Err(format!(
                "its signature is for {}, not {url}",
                signature.place.as_str()
            ));
        }
        if !keys.any(|key| signature.verify(key)) {
            return Err("its signature does not match it".to_owned());
        }
        Ok(())
    }
}

/// Whether a list of URLs allows `url`. A list left out allows everything.
fn allows(list: Option<&[crate::prefix::Prefix]>, url: &Url) -> bool {
    list.is_none_or(|list| list.iter().any(|prefix| prefix.matches(url)))
}

fn manifest_refusal(settings: &Settings, url: &Url, why: &str) -> PolicyError {
    let level = settings.level;
    if settings.require_signed {
        let problem = format!("it opens only signed desks, and the desk at {url}: {why}");
        return refuse(level, "RequireSignedManifest", problem, SIGN_FIX);
    }
    let problem = format!("it does not allow the desk at {url}, and {why}");
    let fix = format!("ask IT to allow it, or {SIGN_FIX}");
    refuse(level, "AllowedManifestUrls", problem, &fix)
}

fn refuse(level: Level, key: &'static str, problem: String, fix: &str) -> PolicyError {
    PolicyError::Refused(Refusal {
        level,
        key,
        problem,
        fix: fix.to_owned(),
    })
}
