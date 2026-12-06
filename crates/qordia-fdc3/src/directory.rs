//! The apps the agent knows: the platform manifest's and the desk's modules, as FDC3 metadata,
//! with the intents each handles.

use std::collections::BTreeMap;

use qordia_core::{AppId, InstanceId, without_directory};
use qordia_manifest::{App, Manifest};
use qordia_modules::Module;
use qordia_types::fdc3::{AppIdentifier, AppMetadata, Icon, Image};
use qordia_types::manifest_v1::IntentHandler;

/// The manifest's apps, in its order, then the desk's modules, as the agent describes them to
/// other apps.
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
    /// Whether the agent may start an instance, as `open` and raising an intent do. Only the
    /// runtime starts a module, so only a running one handles intents.
    pub(crate) launchable: bool,
}

impl Directory {
    /// The directory of `manifest`'s apps and the desk's `modules`.
    #[must_use]
    pub fn new<'a>(manifest: &Manifest, modules: impl IntoIterator<Item = &'a Module>) -> Self {
        let apps = manifest.apps().iter().map(|app| Listing {
            id: app.id.clone(),
            metadata: app_metadata(app),
            intents: app.intents.clone(),
            launchable: true,
        });
        let modules = modules.into_iter().map(|module| Listing {
            id: module.id.app_id().clone(),
            metadata: module_metadata(module),
            intents: module.contributes.intents.clone(),
            launchable: false,
        });
        Self {
            apps: apps.chain(modules).collect(),
        }
    }

    /// Every app and module, in the manifest's order.
    pub(crate) fn apps(&self) -> &[Listing] {
        &self.apps
    }

    /// The app or module `app_id`, or `None` when the desk has none. An id with its directory,
    /// as in `chart@apps.acme.example`, and one without name the same app, unless another app has
    /// exactly the id asked for. No module has an app's id with or without its directory.
    pub(crate) fn find(&self, app_id: &str) -> Option<&Listing> {
        let find = |same: fn(&str, &str) -> bool| {
            let mut apps = self.apps.iter();
            apps.find(|app| same(app.id.as_str(), app_id))
        };
        find(|id, wanted| id == wanted).or_else(|| {
            find(|id, wanted| without_directory(id) == wanted || id == without_directory(wanted))
        })
    }

    /// The metadata of one instance of `app`, or `None` when the desk has no such app or
    /// module.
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

/// The metadata of `id`, titled `title`, and nothing more.
fn metadata(id: &AppId, title: &str) -> AppMetadata {
    AppMetadata {
        app_id: id.to_string(),
        description: None,
        desktop_agent: None,
        icons: Vec::new(),
        instance_id: None,
        instance_metadata: serde_json::Map::new(),
        name: None,
        result_type: None,
        screenshots: Vec::new(),
        title: Some(title.to_owned()),
        tooltip: None,
        version: None,
    }
}

/// How FDC3 describes the manifest's app `app`, without an instance: its title, description,
/// icons, screenshots, tooltip and version.
#[must_use]
pub fn app_metadata(app: &App) -> AppMetadata {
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
        description: listing.description.clone(),
        icons: icons.collect(),
        screenshots: screenshots.collect(),
        tooltip: listing.tooltip.clone(),
        version: listing.version.clone(),
        ..metadata(&app.id, &app.title)
    }
}

fn module_metadata(module: &Module) -> AppMetadata {
    AppMetadata {
        description: module.description.clone(),
        version: Some(module.version.to_string()),
        ..metadata(module.id.app_id(), &module.title)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use url::Url;

    use super::*;

    #[test]
    fn an_app_is_found_with_or_without_its_directory() {
        let app = |id| {
            json!({ "appId": id, "title": id, "type": "web",
                "details": { "url": "https://acme.example/" } })
        };
        let apps = [
            "chart",
            "chart@acme.example",
            "news@acme.example",
            "blotter",
        ]
        .map(app);
        let manifest = json!({ "platform": { "id": "d", "name": "D" }, "apps": apps });
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let text = manifest.to_string();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        let directory = Directory::new(&manifest, []);
        for (wanted, found) in [
            ("chart", Some("chart")),
            ("chart@acme.example", Some("chart@acme.example")),
            ("chart@other.example", Some("chart")),
            ("news", Some("news@acme.example")),
            ("news@other.example", None),
            ("blotter@acme.example", Some("blotter")),
            ("blot", None),
        ] {
            let app = directory.find(wanted).map(|app| app.id.as_str());
            assert_eq!(app, found, "{wanted}");
        }
    }
}
