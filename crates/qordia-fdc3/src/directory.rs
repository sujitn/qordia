//! The apps the agent knows: the platform manifest's, as FDC3 metadata, with the intents each
//! handles.

use std::collections::BTreeMap;

use qordia_core::{AppId, InstanceId};
use qordia_manifest::{App, Manifest};
use qordia_types::fdc3::{AppIdentifier, AppMetadata, Icon, Image};
use qordia_types::manifest_v1::IntentHandler;

/// The manifest's apps, in its order, as the agent describes them to other apps.
#[derive(Debug)]
pub struct Directory {
    apps: Vec<Listing>,
}

/// One app of the manifest.
#[derive(Debug)]
pub(crate) struct Listing {
    pub(crate) id: AppId,
    /// How FDC3 describes it, without an instance.
    pub(crate) metadata: AppMetadata,
    /// The intents it handles, by name.
    pub(crate) intents: BTreeMap<String, IntentHandler>,
}

impl Directory {
    /// The directory of `manifest`'s apps.
    #[must_use]
    pub fn new(manifest: &Manifest) -> Self {
        let apps = manifest.apps().iter().map(|app| Listing {
            id: app.id.clone(),
            metadata: metadata(app),
            intents: app.intents.clone(),
        });
        Self {
            apps: apps.collect(),
        }
    }

    /// Every app, in the manifest's order.
    pub(crate) fn apps(&self) -> &[Listing] {
        &self.apps
    }

    /// The app `app_id`, or `None` when the manifest has no such app.
    pub(crate) fn find(&self, app_id: &str) -> Option<&Listing> {
        self.apps.iter().find(|app| app.id.as_str() == app_id)
    }

    /// The metadata of one instance of `app`, or `None` when the manifest has no such app.
    pub(crate) fn instance_metadata(
        &self,
        app: &AppId,
        instance: &InstanceId,
    ) -> Option<AppMetadata> {
        let mut metadata = self.find(app.as_str())?.metadata.clone();
        metadata.instance_id = Some(instance.to_string());
        Some(metadata)
    }
}

/// What an app looks for: an intent, for a context type and with a result type when given.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wanted<'a> {
    pub(crate) intent: &'a str,
    pub(crate) context_type: Option<&'a str>,
    pub(crate) result_type: Option<&'a str>,
}

impl<'a> Wanted<'a> {
    /// `intent` for a context of `context_type`, giving `result_type` when there is one.
    pub(crate) fn for_context(
        intent: &'a str,
        context_type: &'a str,
        result_type: Option<&'a str>,
    ) -> Self {
        Self {
            intent,
            context_type: Some(context_type),
            result_type,
        }
    }

    /// Whether `handler`, declared for the intent, takes the context type and gives the result
    /// type wanted.
    fn matches(self, handler: &IntentHandler) -> bool {
        let contexts = &handler.contexts;
        let takes = self
            .context_type
            .is_none_or(|t| contexts.iter().any(|c| c == t));
        let real = handler.result_type.as_deref();
        takes && self.result_type.is_none_or(|t| gives(real, t))
    }
}

impl Listing {
    /// Its handler for `wanted`, when it declares one that matches.
    pub(crate) fn handler(&self, wanted: Wanted<'_>) -> Option<&IntentHandler> {
        let handler = self.intents.get(wanted.intent)?;
        wanted.matches(handler).then_some(handler)
    }

    /// Whether an instance of it that listens for the intent takes `wanted`: the app declares
    /// a handler that matches, or declares none for that intent (it listens at run time) and
    /// no result type is wanted, since nothing says what such a handler returns.
    pub(crate) fn takes(&self, wanted: Wanted<'_>) -> bool {
        match self.intents.get(wanted.intent) {
            Some(handler) => wanted.matches(handler),
            None => wanted.result_type.is_none(),
        }
    }
}

/// Whether a handler whose result is `real` gives what `wanted` asks for: that type, or any
/// channel when `wanted` is `channel`.
fn gives(real: Option<&str>, wanted: &str) -> bool {
    real.is_some_and(|real| real == wanted || (wanted == "channel" && real.starts_with("channel<")))
}

/// How FDC3 addresses the instance that `metadata` describes.
pub(crate) fn identifier(metadata: &AppMetadata) -> AppIdentifier {
    AppIdentifier {
        app_id: metadata.app_id.clone(),
        instance_id: metadata.instance_id.clone(),
        desktop_agent: None,
    }
}

fn metadata(app: &App) -> AppMetadata {
    let listing = &app.listing;
    let icons = listing.icons.iter().map(|icon| Icon {
        src: icon.src.clone(),
        size: icon.size.clone(),
        type_: icon.type_.clone(),
    });
    let screenshots = listing.screenshots.iter().map(|shot| Image {
        src: shot.src.clone(),
        size: shot.size.clone(),
        type_: shot.type_.clone(),
        label: shot.label.clone(),
    });
    AppMetadata {
        app_id: app.id.to_string(),
        description: listing.description.clone(),
        desktop_agent: None,
        icons: icons.collect(),
        instance_id: None,
        instance_metadata: serde_json::Map::new(),
        name: None,
        result_type: None,
        screenshots: screenshots.collect(),
        title: Some(app.title.clone()),
        tooltip: listing.tooltip.clone(),
        version: listing.version.clone(),
    }
}
