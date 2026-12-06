//! Where a raised intent goes. Deciding it changes nothing, so the rules can be tested as a
//! property; raising the intent then acts on the answer.

use qordia_core::{AppId, InstanceId};
use qordia_types::fdc3::{AppIdentifier, AppIntent, AppMetadata, ResolveError};

use crate::agent::Agent;
use crate::connection::Connection;
use crate::directory::{Listing, Wanted};

/// Where a raised intent goes, and as which intent.
#[derive(Debug)]
pub(crate) enum Resolution {
    /// To this connected instance, of this app, once it listens for the intent.
    Use {
        instance: InstanceId,
        app: AppId,
        intent: String,
    },
    /// To a new instance of this app, once it listens for the intent.
    Launch { app: AppId, intent: String },
    /// To the app the user chooses among these.
    Choose(Vec<AppIntent>),
}

impl Agent {
    /// Where an intent raised with a context of `context_type` goes. `intents` are the ones it
    /// may be, in order: one for `raiseIntent`; for `raiseIntentForContext`, those the desk's
    /// apps and modules declare for the context type. `new_instance` is what the app said about
    /// launching one; a target app without an instance gets a new one unless it said otherwise.
    /// A target module gets its running instance, since only the runtime starts one.
    ///
    /// # Errors
    ///
    /// `TargetAppUnavailable` for a target app the desk does not have, or a target module that
    /// does not run or must be new, `TargetInstanceUnavailable` when the instance it must go to
    /// does not run, and `NoAppsFound` when nothing handles the intent.
    pub(crate) fn resolve(
        &self,
        intents: &[&str],
        context_type: &str,
        target: Option<&AppIdentifier>,
        new_instance: Option<bool>,
    ) -> Result<Resolution, ResolveError> {
        let Some(target) = target else {
            let options = self.app_intents(intents, context_type, None);
            return Ok(choose(self.narrow(options, new_instance)?));
        };
        let listing = self.directory.find(&target.app_id);
        let listing = listing.ok_or(ResolveError::TargetAppUnavailable)?;
        if let Some(instance) = &target.instance_id {
            let (instance, connection) = self.instance_of(instance, listing)?;
            return self.resolve_instance(intents, context_type, listing, instance, connection);
        }
        if !listing.launchable {
            if new_instance == Some(true) {
                return Err(ResolveError::TargetAppUnavailable);
            }
            let of_module =
                |(_, c): &(&InstanceId, &Connection)| c.metadata.app_id == listing.id.as_str();
            let running = self.connections.iter().find(of_module);
            let (instance, connection) = running.ok_or(ResolveError::TargetAppUnavailable)?;
            let instance = instance.clone();
            return self.resolve_instance(intents, context_type, listing, instance, connection);
        }
        if new_instance != Some(false) {
            let intent = declared(listing, intents, context_type);
            return Ok(Resolution::Launch {
                app: listing.id.clone(),
                intent: intent.ok_or(ResolveError::NoAppsFound)?.to_owned(),
            });
        }
        let options = self.app_intents(intents, context_type, None);
        let options = only(options, |app| app.app_id == listing.id.as_str());
        let mut options = self.narrow(options, new_instance)?;
        options.truncate(1);
        Ok(choose(options))
    }

    /// Where an intent raised at one instance of `listing`'s app goes: there, as the first intent
    /// it listens for or, when it listens for none yet, the first its app declares.
    fn resolve_instance(
        &self,
        intents: &[&str],
        context_type: &str,
        listing: &Listing,
        instance: InstanceId,
        connection: &Connection,
    ) -> Result<Resolution, ResolveError> {
        let wanted = |intent| Wanted::for_context(intent, context_type, None);
        let mut listens = intents.iter().filter(|i| self.takes(connection, wanted(i)));
        let intent = listens.next().copied();
        let intent = intent.or_else(|| declared(listing, intents, context_type));
        Ok(Resolution::Use {
            instance,
            app: listing.id.clone(),
            intent: intent.ok_or(ResolveError::NoAppsFound)?.to_owned(),
        })
    }

    /// The connected instance `instance` of `listing`'s app.
    pub(crate) fn instance_of(
        &self,
        instance: &str,
        listing: &Listing,
    ) -> Result<(InstanceId, &Connection), ResolveError> {
        let instance = InstanceId::parse(instance);
        let instance = instance.map_err(|_| ResolveError::TargetInstanceUnavailable)?;
        let connection = self.connections.get(&instance);
        let connection = connection.filter(|c| c.metadata.app_id == listing.id.as_str());
        let connection = connection.ok_or(ResolveError::TargetInstanceUnavailable)?;
        Ok((instance, connection))
    }

    /// The `options` that `new_instance` allows: new instances, running ones, or both.
    fn narrow(
        &self,
        options: Vec<AppIntent>,
        new_instance: Option<bool>,
    ) -> Result<Vec<AppIntent>, ResolveError> {
        if options.is_empty() {
            return Err(ResolveError::NoAppsFound);
        }
        let Some(new_instance) = new_instance else {
            return Ok(options);
        };
        let is_running = |app: &AppMetadata| app.instance_id.is_some();
        let (allowed, otherwise) = if new_instance {
            let new = only(options, |app| !is_running(app));
            (new, ResolveError::NoAppsFound)
        } else {
            let listens = options.iter().flat_map(|o| &o.apps).any(is_running);
            let running = if listens {
                only(options, is_running)
            } else {
                self.running(options)
            };
            (running, ResolveError::TargetInstanceUnavailable)
        };
        if allowed.is_empty() {
            return Err(otherwise);
        }
        Ok(allowed)
    }

    /// `options` with every connected instance of their apps in place of the apps.
    fn running(&self, mut options: Vec<AppIntent>) -> Vec<AppIntent> {
        for option in &mut options {
            let connected = self.connections.values().map(|c| &c.metadata);
            let listed = |m: &&AppMetadata| option.apps.iter().any(|app| app.app_id == m.app_id);
            option.apps = connected.filter(listed).cloned().collect();
        }
        only(options, |_| true)
    }
}

/// The first of `intents` that `listing`'s app declares for `context_type`.
fn declared<'a>(listing: &Listing, intents: &[&'a str], context_type: &str) -> Option<&'a str> {
    let wanted = |intent| Wanted::for_context(intent, context_type, None);
    let mut declares = intents
        .iter()
        .filter(|i| listing.handler(wanted(i)).is_some());
    declares.next().copied()
}

/// `options` with the apps that `keep` keeps, without the intents that leaves none for.
fn only(mut options: Vec<AppIntent>, keep: impl Fn(&AppMetadata) -> bool) -> Vec<AppIntent> {
    for option in &mut options {
        option.apps.retain(&keep);
    }
    options.retain(|option| !option.apps.is_empty());
    options
}

/// Where an intent with these options goes: to the only one, or where the user chooses.
fn choose(options: Vec<AppIntent>) -> Resolution {
    let single = match options.as_slice() {
        [only] => one_app(only),
        _ => None,
    };
    single.unwrap_or(Resolution::Choose(options))
}

/// Where an intent goes when all its options are one app's: to that app's one running
/// instance, or to a new one when none runs. `None` when the user has a choice to make.
fn one_app(options: &AppIntent) -> Option<Resolution> {
    let first = options.apps.first()?;
    if options.apps.iter().any(|app| app.app_id != first.app_id) {
        return None;
    }
    let running = options.apps.iter();
    let mut running = running.filter_map(|app| app.instance_id.as_deref());
    let app = AppId::parse(&first.app_id).ok()?;
    let intent = options.intent.name.clone();
    match (running.next(), running.next()) {
        (Some(instance), None) => Some(Resolution::Use {
            instance: InstanceId::parse(instance).ok()?,
            app,
            intent,
        }),
        (None, _) => Some(Resolution::Launch { app, intent }),
        (Some(_), Some(_)) => None,
    }
}
