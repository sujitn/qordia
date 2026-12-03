//! Where a raised intent goes. Deciding it changes nothing, so the rules can be tested as a
//! property; raising the intent then acts on the answer.

use qordia_core::{AppId, InstanceId};
use qordia_types::fdc3::{AppIdentifier, AppIntent, ResolveError};

use crate::agent::Agent;
use crate::connection::Connection;
use crate::directory::Wanted;

/// Where a raised intent goes, and as which intent.
#[derive(Debug, PartialEq)]
pub(crate) enum Resolution {
    /// To this connected instance, now.
    Deliver {
        instance: InstanceId,
        intent: String,
    },
    /// To this connected instance, of this app, once it listens for the intent.
    WaitFor {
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
    /// may be, in order: one for `raiseIntent`; for `raiseIntentForContext`, those the
    /// manifest's apps declare for the context type.
    ///
    /// # Errors
    ///
    /// `TargetAppUnavailable` or `TargetInstanceUnavailable` for a target the desk does not
    /// have, and `NoAppsFound` when nothing handles the intent.
    pub(crate) fn resolve(
        &self,
        intents: &[&str],
        context_type: &str,
        target: Option<&AppIdentifier>,
    ) -> Result<Resolution, ResolveError> {
        let Some(target) = target else {
            return self.resolve_any(intents, context_type);
        };
        let wanted = |intent| Wanted::for_context(intent, context_type, None);
        let listing = self.directory.find(&target.app_id);
        let listing = listing.ok_or(ResolveError::TargetAppUnavailable)?;
        let declared = intents
            .iter()
            .find(|i| listing.handler(wanted(i)).is_some());
        let declared = declared.map(|intent| (*intent).to_owned());
        let Some(instance) = &target.instance_id else {
            let intent = declared.ok_or(ResolveError::NoAppsFound)?;
            let app = listing.id.clone();
            return Ok(Resolution::Launch { app, intent });
        };
        let (instance, connection) = self.instance_of(instance, &target.app_id)?;
        if let Some(intent) = intents.iter().find(|i| self.takes(connection, wanted(i))) {
            let intent = (*intent).to_owned();
            return Ok(Resolution::Deliver { instance, intent });
        }
        let intent = declared.ok_or(ResolveError::NoAppsFound)?;
        let app = listing.id.clone();
        Ok(Resolution::WaitFor {
            instance,
            app,
            intent,
        })
    }

    /// The connected instance `instance` of `app_id`.
    pub(crate) fn instance_of(
        &self,
        instance: &str,
        app_id: &str,
    ) -> Result<(InstanceId, &Connection), ResolveError> {
        let instance = InstanceId::parse(instance);
        let instance = instance.map_err(|_| ResolveError::TargetInstanceUnavailable)?;
        let connection = self.connections.get(&instance);
        let connection = connection.filter(|c| c.metadata.app_id == app_id);
        let connection = connection.ok_or(ResolveError::TargetInstanceUnavailable)?;
        Ok((instance, connection))
    }

    /// Where an intent raised at no app in particular goes: the one app that handles it, or
    /// the user's choice.
    fn resolve_any(
        &self,
        intents: &[&str],
        context_type: &str,
    ) -> Result<Resolution, ResolveError> {
        let options = self.app_intents(intents, context_type, None);
        if options.is_empty() {
            return Err(ResolveError::NoAppsFound);
        }
        let single = match options.as_slice() {
            [only] => one_app(only),
            _ => None,
        };
        Ok(single.unwrap_or(Resolution::Choose(options)))
    }
}

/// Where an intent goes when all its options are one app's: to that app's one running
/// instance, or to a new one when none runs. `None` when the user has a choice to make.
fn one_app(options: &AppIntent) -> Option<Resolution> {
    let first = options.apps.first()?;
    if options.apps.iter().any(|app| app.app_id != first.app_id) {
        return None;
    }
    let mut running = options
        .apps
        .iter()
        .filter_map(|app| app.instance_id.as_deref());
    let intent = options.intent.name.clone();
    match (running.next(), running.next()) {
        (Some(instance), None) => {
            let instance = InstanceId::parse(instance).ok()?;
            Some(Resolution::Deliver { instance, intent })
        }
        (None, _) => {
            let app = AppId::parse(&first.app_id).ok()?;
            Some(Resolution::Launch { app, intent })
        }
        (Some(_), Some(_)) => None,
    }
}
