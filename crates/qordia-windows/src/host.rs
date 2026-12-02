//! The `WindowHost` port and what flows across it.

use qordia_core::{AppId, AppKey, InstanceId};
use url::Url;

use crate::geometry::Size;

/// The `WindowHost` port: creates and closes native windows. `qordia-adapter-tauri`
/// implements it, and `fakes::FakeWindowHost` records requests for tests.
///
/// Both methods only make requests. On Windows a webview cannot be built inside an event
/// handler without deadlocking, so the host acts later and reports what happened as a
/// [`HostEvent`], which the runtime passes to [`crate::WindowRegistry::apply`].
pub trait WindowHost: Send + Sync {
    /// Requests a window for `spec`. When this returns `Ok`, the host reports exactly one
    /// [`HostEvent::Opened`] or [`HostEvent::OpenFailed`] for `spec.instance` later.
    ///
    /// # Errors
    ///
    /// [`HostError`] when the host cannot take the request. No event follows.
    fn open(&self, spec: WindowSpec) -> Result<(), HostError>;

    /// Requests that the window of `instance` close. The host reports
    /// [`HostEvent::Closed`] once it is gone.
    ///
    /// # Errors
    ///
    /// [`HostError`] when the host has no such window or cannot take the request.
    fn close(&self, instance: &InstanceId) -> Result<(), HostError>;
}

/// What the host reports about a window it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The window exists and its page is loading.
    Opened(InstanceId),
    /// The window could not be created.
    OpenFailed {
        /// The instance that will not open.
        instance: InstanceId,
        /// Why.
        reason: HostError,
    },
    /// The window is gone: closed by the user, by the app, or on request.
    Closed(InstanceId),
}

/// Everything the host needs to open one app window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSpec {
    /// The app, as the manifest names it.
    pub app: AppId,
    /// The new instance. The host derives the window's label from it and `key`.
    pub instance: InstanceId,
    /// The app's key, which ties the window to the app's capability and bundle origin.
    pub key: AppKey,
    /// Window title.
    pub title: String,
    /// What the window shows.
    pub content: Content,
    /// Initial size.
    pub size: Size,
    /// Whether the user can resize the window.
    pub resizable: bool,
}

/// What an app window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// A page on the network: a remote site, or a dev server on localhost.
    Remote(Url),
    /// A page of the app's static bundle, which the host serves under the app's own origin.
    Bundle {
        /// The entry's path in the bundle, with any query and fragment, such as `/index.html`.
        path: String,
    },
}

/// Why the host could not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    /// The host has no window for the instance.
    #[error("the host has no window for instance {0}")]
    NoSuchWindow(InstanceId),
    /// The native window system failed.
    #[error("the window host failed: {0}")]
    Failed(String),
}
