//! The choices the user picks from when more than one app can handle a raised intent. The
//! options come from the raising page, so only what the manifest and the window registry vouch
//! for is offered, under the manifest's names.

use std::collections::BTreeSet;

use qordia_core::{AppId, InstanceId, Limit};
use qordia_types::fdc3::{AppIntent, AppMetadata};

use super::Runtime;

/// The most options read, and so the most choices shown: every app and every window once.
const CHOICES: usize = Limit::Apps.max() + Limit::Windows.max();

/// An app, or one of its running instances, that can handle an intent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct IntentChoice {
    /// The intent, as raised.
    pub(super) intent: String,
    /// The intent's display name in the app's manifest entry, or else the intent.
    pub(super) label: String,
    /// The app.
    pub(super) app: AppId,
    /// The app's title in the manifest.
    pub(super) title: String,
    /// The running instance, or `None` for a new one.
    pub(super) instance: Option<InstanceId>,
}

impl Runtime {
    /// The options of a raise the desktop agent left to the user, as the resolver shows them,
    /// each once: new instances of apps the manifest says handle the intent, and instances the
    /// window registry has for the app, with manifest titles. Anything else in `options` is
    /// dropped, and only the first [`CHOICES`] offers are read. There are none while nobody is
    /// signed in.
    pub(super) fn intent_choices(&self, options: &[AppIntent]) -> Vec<IntentChoice> {
        if self.user().is_err() {
            return Vec::new();
        }
        let offered = options.iter().flat_map(|option| {
            let intent = option.intent.name.as_str();
            option.apps.iter().map(move |app| (intent, app))
        });
        let mut seen = BTreeSet::new();
        offered
            .take(CHOICES)
            .filter_map(|(intent, app)| self.choice(intent, app))
            .filter(|choice| seen.insert(choice.clone()))
            .collect()
    }

    fn choice(&self, intent: &str, offered: &AppMetadata) -> Option<IntentChoice> {
        if intent.is_empty() || Limit::IdLength.check(intent.len()).is_err() {
            return None;
        }
        let app = self.manifest.app(&AppId::parse(&offered.app_id).ok()?)?;
        let declared = app.intents.get(intent);
        let instance = match offered.instance_id.as_deref() {
            // A new instance listens only for the intents its manifest entry declares.
            None if declared.is_none() => return None,
            None => None,
            Some(id) => {
                let id = InstanceId::parse(id).ok()?;
                if self.registry().app_of(&id) != Some(&app.id) {
                    return None;
                }
                Some(id)
            }
        };
        let label = declared.and_then(|handler| handler.display_name.clone());
        Some(IntentChoice {
            intent: intent.to_owned(),
            label: label.unwrap_or_else(|| intent.to_owned()),
            app: app.id.clone(),
            title: app.title.clone(),
            instance,
        })
    }
}
