//! The apps the agent knows: the platform manifest's, as FDC3 metadata.

use std::collections::BTreeMap;

use qordia_core::{AppId, InstanceId};
use qordia_manifest::{App, Manifest};
use qordia_types::fdc3::{AppIdentifier, AppMetadata, Icon, Image};

/// The manifest's apps, as the agent describes them to other apps.
#[derive(Debug)]
pub struct Directory {
    apps: BTreeMap<AppId, AppMetadata>,
}

impl Directory {
    /// The directory of `manifest`'s apps.
    #[must_use]
    pub fn new(manifest: &Manifest) -> Self {
        let apps = manifest
            .apps()
            .iter()
            .map(|app| (app.id.clone(), metadata(app)))
            .collect();
        Self { apps }
    }

    /// The app `app_id` and its metadata, or `None` when the manifest has no such app.
    pub(crate) fn find(&self, app_id: &str) -> Option<(&AppId, &AppMetadata)> {
        self.apps.get_key_value(&AppId::parse(app_id).ok()?)
    }

    /// The metadata of one instance of `app`, or `None` when the manifest has no such app.
    pub(crate) fn instance_metadata(
        &self,
        app: &AppId,
        instance: &InstanceId,
    ) -> Option<AppMetadata> {
        let mut metadata = self.apps.get(app)?.clone();
        metadata.instance_id = Some(instance.to_string());
        Some(metadata)
    }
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
