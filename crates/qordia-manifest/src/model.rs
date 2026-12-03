//! The checked manifest: typed ids, resolved locations and validated sizes. Every value
//! here passed the checks in `check`, so consumers need not check again.

use std::collections::{BTreeMap, BTreeSet};

use qordia_core::{AppId, AppKey, Id, IdKind};
use qordia_types::manifest_v1::{self, Icon, IntentHandler, Permission, Screenshot};
use qordia_windows::Size;
use url::Url;

/// Marker for [`WorkspaceId`].
pub enum WorkspaceKind {}
impl IdKind for WorkspaceKind {
    const NAME: &'static str = "workspace";
}
/// The `id` of a workspace in the manifest.
pub type WorkspaceId = Id<WorkspaceKind>;

/// A checked platform manifest. App ids, app keys and workspace ids are unique, and every
/// workspace names only apps in the manifest.
#[derive(Debug)]
pub struct Manifest {
    pub(crate) location: Url,
    pub(crate) desk_id: String,
    pub(crate) platform: Platform,
    pub(crate) apps: Vec<App>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) start_workspace: Option<WorkspaceId>,
}

impl Manifest {
    /// Where the manifest was loaded from, after any redirects.
    #[must_use]
    pub fn location(&self) -> &Url {
        &self.location
    }

    /// A stable name for this desk: `platform.id`, plus the host when the manifest came from
    /// the network. The runtime keys each desk's data and single-instance lock on it.
    #[must_use]
    pub fn desk_id(&self) -> &str {
        &self.desk_id
    }

    /// The desk's identity and branding.
    #[must_use]
    pub fn platform(&self) -> &Platform {
        &self.platform
    }

    /// The apps, in manifest order.
    #[must_use]
    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    /// The app with this id.
    #[must_use]
    pub fn app(&self, id: &AppId) -> Option<&App> {
        self.apps.iter().find(|app| app.id == *id)
    }

    /// The workspaces, in manifest order.
    #[must_use]
    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    /// The workspace to open at start-up, if `platform.startWorkspace` names one.
    #[must_use]
    pub fn start_workspace(&self) -> Option<&Workspace> {
        let id = self.start_workspace.as_ref()?;
        self.workspaces.iter().find(|w| w.id == *id)
    }
}

/// The desk's identity and branding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platform {
    /// `platform.id`: lowercase letters, digits and hyphens.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Tray and window icon: a `file:` URL in the manifest's folder, or a network URL.
    pub icon: Option<Url>,
}

/// One app the desk can launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// `appId`.
    pub id: AppId,
    /// The id's key, unique in this manifest.
    pub key: AppKey,
    /// Display title.
    pub title: String,
    /// Where the app loads from.
    pub source: AppSource,
    /// Initial window size.
    pub size: Size,
    /// Whether the user can resize its windows.
    pub resizable: bool,
    /// The platform features it may use. Nothing else is granted.
    pub permissions: BTreeSet<Permission>,
    /// How it describes itself to other FDC3 apps.
    pub listing: Listing,
    /// The intents it handles (`interop.intents.listensFor`), by name. Each names at least one
    /// context type.
    pub intents: BTreeMap<String, IntentHandler>,
    /// The entry as the manifest has it.
    pub record: manifest_v1::App,
}

/// How an app describes itself to other FDC3 apps: the App Directory fields of its FDC3
/// `AppMetadata`. Every image `src` is an absolute network URL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// `version`.
    pub version: Option<String>,
    /// `tooltip`.
    pub tooltip: Option<String>,
    /// `description`.
    pub description: Option<String>,
    /// `icons`.
    pub icons: Vec<Icon>,
    /// `screenshots`.
    pub screenshots: Vec<Screenshot>,
}

/// Where an app loads from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppSource {
    /// A network URL: https, or http on a loopback host.
    Remote(Url),
    /// A static bundle folder inside the manifest's folder, served by the runtime.
    Bundle {
        /// The folder, as a `file:` URL ending in `/`.
        root: Url,
        /// The entry page's path in the folder, with any query and fragment.
        entry: String,
    },
}

/// A named set of apps to open together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// `id`, unique in this manifest.
    pub id: WorkspaceId,
    /// Display title.
    pub title: String,
    /// The apps to open, in order. Each is in the manifest.
    pub apps: Vec<AppId>,
}
