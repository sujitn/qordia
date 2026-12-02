//! The apps the agent knows: the platform manifest's, as FDC3 metadata.

use std::collections::BTreeMap;

use qordia_core::{AppId, InstanceId};
use qordia_manifest::{App, Manifest};
use qordia_types::fdc3::{AppIdentifier, AppMetadata};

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
    AppMetadata {
        app_id: app.id.to_string(),
        description: None,
        desktop_agent: None,
        icons: Vec::new(),
        instance_id: None,
        instance_metadata: serde_json::Map::new(),
        name: None,
        result_type: None,
        screenshots: Vec::new(),
        title: Some(app.title.clone()),
        tooltip: None,
        version: None,
    }
}
