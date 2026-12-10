//! The checked manifest: typed ids, resolved locations and validated sizes. Every value
//! here passed the checks in `check`, so consumers need not check again.

use core::fmt;
use core::time::Duration;
use std::collections::{BTreeMap, BTreeSet};

use qordia_core::{AppId, AppKey, Id, IdKind, Scope};
use qordia_types::manifest_v1::{self, Icon, IntentHandler, LocalMode, Permission, Screenshot};
use qordia_windows::Size;
use qordia_workspace::{Key, PlatformId};
use url::Url;

use crate::hotkey::Hotkey;
use crate::integrity::Integrity;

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
    pub(crate) source: Source,
    pub(crate) desk_id: String,
    pub(crate) platform: Platform,
    pub(crate) apps: Vec<App>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) start_workspace: Option<WorkspaceId>,
    pub(crate) auth: Option<Auth>,
    pub(crate) state: State,
    pub(crate) modules: Vec<ModuleEntry>,
}

/// The bytes a manifest was parsed from, of which `Debug` shows only how many there are, as
/// they may hold what the desk keeps secret.
pub(crate) struct Source(pub(crate) Vec<u8>);

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Manifest {
    /// Where the manifest was loaded from, after any redirects.
    #[must_use]
    pub fn location(&self) -> &Url {
        &self.location
    }

    /// The bytes it was parsed from, as they were loaded.
    #[must_use]
    pub fn source(&self) -> &[u8] {
        &self.source.0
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

    /// How the desk's user signs in, if they do.
    #[must_use]
    pub const fn auth(&self) -> Option<&Auth> {
        self.auth.as_ref()
    }

    /// How layouts and app state are kept.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Keeps layouts and app state in memory only, whatever the manifest asks for, as machine
    /// policy may require.
    pub const fn keep_in_memory(&mut self) {
        self.state.local = LocalMode::Memory;
    }

    /// Lets the desk work for at most `grace` when it cannot reach its sign-in provider, as machine
    /// policy may require.
    pub fn limit_offline(&mut self, grace: Duration) {
        if let Some(auth) = &mut self.auth {
            auth.offline = Some(grace);
        }
    }

    /// The modules the desk lists, in order, or Qordia's own ([`FIRST_PARTY`]) when it has no
    /// `modules` list. No two have the same source.
    ///
    /// [`FIRST_PARTY`]: crate::FIRST_PARTY
    #[must_use]
    pub fn modules(&self) -> &[ModuleEntry] {
        &self.modules
    }
}

/// A module the desk lists. What the module is and asks for is in its own manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleEntry {
    /// Where it comes from.
    pub source: ModuleSource,
    /// The most it may have, when the desk lists any (`permissions`).
    pub permissions: Option<BTreeSet<Permission>>,
    /// Values for its settings, by name, not yet checked against those it declares.
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// Keys for its commands, by command id, not yet checked against those it contributes.
    pub hotkeys: BTreeMap<String, Hotkey>,
}

impl ModuleEntry {
    /// The npm package `name`, listed with nothing more.
    #[must_use]
    pub fn package(name: &str) -> Self {
        Self {
            source: ModuleSource::Package(name.to_owned()),
            permissions: None,
            settings: serde_json::Map::new(),
            hotkeys: BTreeMap::new(),
        }
    }
}

/// Where a module comes from. Each holds a `qordia-module.json`, a `.tgz` once unpacked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleSource {
    /// An npm package, by name, such as `@qordia/dock`.
    Package(String),
    /// A local folder, as a `file:` URL ending in `/`: one inside the manifest's folder, or the
    /// runtime's own inspector's.
    Folder(Url),
    /// A folder on the network, ending in `/`: https, or http on a loopback host.
    Remote(Url),
    /// A module's `.tgz`, local or on the network, which runs only if it matches its integrity.
    Pinned {
        /// The `.tgz`.
        tarball: Url,
        /// What it hashes to.
        integrity: Integrity,
    },
}

/// How the desk's user signs in, through an OIDC provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Auth {
    /// The provider's issuer URL, as its own documents spell it.
    pub issuer: String,
    /// The desk's public client id there.
    pub client_id: String,
    /// The scopes apps may have tokens for, `openid` among them.
    pub scopes: BTreeSet<Scope>,
    /// Where the provider sends the browser back to: http on a loopback host, or
    /// `qordia://auth`.
    pub redirect: Url,
    /// How long the user may be idle before the desk locks.
    pub idle: Option<Duration>,
    /// How long after sign-in the desk locks.
    pub longest: Option<Duration>,
    /// How long the desk works when it cannot reach the provider, counted from when the provider
    /// last confirmed the session. Machine policy sets it, not the manifest.
    pub offline: Option<Duration>,
    /// The roles the desk grants its user, if any.
    pub roles: Option<Roles>,
}

/// The roles a desk grants its user, from a claim of the provider's ID token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roles {
    /// The claim, as the provider names it, such as `groups`.
    pub claim: String,
    /// Each role, by name, and the values of the claim that grant it.
    pub grants: BTreeMap<String, BTreeSet<String>>,
}

/// How layouts and app state are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// How often the open windows are saved for the next start.
    pub autosave: Duration,
    /// Where the desk keeps its own copy of them.
    pub local: LocalMode,
    /// The service that keeps them too, if there is one.
    pub remote: Option<RemoteState>,
    /// The team's saved workspace that users start with.
    pub workspace: Option<Key>,
}

/// The state service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteState {
    /// Its URL: https, or http on a loopback host.
    pub url: Url,
    /// The scopes of an access token for it, which no app may have.
    pub scopes: BTreeSet<Scope>,
    /// Whether to listen for changes.
    pub live: bool,
}

/// The desk's identity and branding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platform {
    /// `platform.id`: lowercase letters, digits and hyphens.
    pub id: PlatformId,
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
    /// The scopes it may have access tokens for, all of them the desk's.
    pub scopes: BTreeSet<Scope>,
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
