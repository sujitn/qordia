//! The `WindowHost` port and what flows across it.

use qordia_core::{AppId, AppKey, InstanceId};
use url::Url;

use crate::edge::Strip;
use crate::geometry::{Corner, Position, Size};
use crate::monitor::Monitor;

/// The `WindowHost` port: creates, places and closes native windows. `qordia-adapter-tauri`
/// implements it, and `fakes::FakeWindowHost` records requests for tests.
///
/// Every method only makes a request. On Windows a webview cannot be built inside an event
/// handler without deadlocking, so the host acts later and reports what happened as a
/// [`HostEvent`], which the runtime passes to [`crate::WindowRegistry::apply`].
pub trait WindowHost: Send + Sync {
    /// Requests a window for `spec`. When this returns `Ok`, the host later reports
    /// [`HostEvent::Opened`] or [`HostEvent::OpenFailed`] for `spec.instance`, or only
    /// [`HostEvent::Closed`] when it closes first.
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

    /// Requests that the window of `instance` move its top left corner to `spot`. The host
    /// reports [`HostEvent::Moved`] once it has.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn move_to(&self, instance: &InstanceId, spot: Spot) -> Result<(), HostError>;

    /// Requests that the content of the window of `instance` become `size`. The host reports
    /// [`HostEvent::Resized`] once it has.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn resize(&self, instance: &InstanceId, size: Size) -> Result<(), HostError>;

    /// Requests that the window of `instance` come to the front with the keyboard. The host
    /// reports [`HostEvent::Focused`] once it has.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn focus(&self, instance: &InstanceId) -> Result<(), HostError>;

    /// Requests that the window of `instance` show, leaving the keyboard where it is where the
    /// system allows, or hide. Hiding does not close it.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn show(&self, instance: &InstanceId, shown: bool) -> Result<(), HostError>;

    /// Requests that the window of `instance` load its page again, as when the user reloads it.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn reload(&self, instance: &InstanceId) -> Result<(), HostError>;

    /// Requests that the window of `instance` keep `strip` and go there, or on `None` give its
    /// strip back. The window ends as asked last. It waits on no thread of the caller's, though
    /// on the window's own thread it may do the work at once. A later [`Self::monitors`] sees the
    /// work area the strip leaves. A host that keeps no strips changes nothing.
    ///
    /// # Errors
    ///
    /// As [`Self::close`].
    fn reserve(&self, instance: &InstanceId, strip: Option<Strip>) -> Result<(), HostError>;

    /// Whether the host keeps strips along the edges of the screen at all.
    fn keeps_edges(&self) -> bool;

    /// The monitors, with the primary one first. Empty when they are not known.
    fn monitors(&self) -> Vec<Monitor>;

    /// Shows or hides every app window, those that open from now on too.
    fn show_apps(&self, shown: bool);

    /// Shows the sign-in page, with the session as it is now, or closes it.
    fn show_sign_in(&self, shown: bool);

    /// Brings the sign-in page to the front as it is, so a sign-in under way goes on, or opens it.
    fn raise_sign_in(&self);

    /// Ends the desk.
    fn quit(&self);
}

/// Where a window goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Where an app says.
    Position(Position),
    /// Where it was before, exactly.
    Corner(Corner),
}

/// What the host reports about a window it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The window exists and its page is loading.
    Opened {
        /// Its instance.
        instance: InstanceId,
        /// Where it opened.
        state: WindowState,
    },
    /// The window could not be created.
    OpenFailed {
        /// The instance that will not open.
        instance: InstanceId,
        /// Why.
        reason: HostError,
    },
    /// The window moved.
    Moved {
        /// Its instance.
        instance: InstanceId,
        /// Where its top left corner is now.
        corner: Corner,
    },
    /// The window changed size, as when it was maximised or restored.
    Resized {
        /// Its instance.
        instance: InstanceId,
        /// The size of its content now.
        size: Size,
        /// Whether it is maximised now.
        maximised: bool,
    },
    /// The window gained or lost the keyboard.
    Focused {
        /// Its instance.
        instance: InstanceId,
        /// Whether it has the keyboard now.
        focused: bool,
    },
    /// The window is gone: closed by the user, by the app, or on request.
    Closed(InstanceId),
    /// The user closed a module's window, which the host kept open.
    CloseRequested(InstanceId),
}

impl HostEvent {
    /// The instance the report is about.
    #[must_use]
    pub const fn instance(&self) -> &InstanceId {
        match self {
            Self::Opened { instance, .. }
            | Self::OpenFailed { instance, .. }
            | Self::Moved { instance, .. }
            | Self::Resized { instance, .. }
            | Self::Focused { instance, .. }
            | Self::Closed(instance)
            | Self::CloseRequested(instance) => instance,
        }
    }
}

/// Where an open window is, and whether it is maximised and has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// Its top left corner.
    pub corner: Corner,
    /// The size of its content.
    pub size: Size,
    /// Whether it is maximised.
    pub maximised: bool,
    /// Whether it has the keyboard.
    pub focused: bool,
}

/// Everything the host needs to open one window of an app or a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSpec {
    /// Whose window it is.
    pub kind: Kind,
    /// The app, as the manifest names it, or the module, by the id FDC3 knows it by.
    pub app: AppId,
    /// The new instance. The host derives the window's label from it, `kind` and `key`.
    pub instance: InstanceId,
    /// The key of the app or module, which ties the window to its capability and origin.
    pub key: AppKey,
    /// Window title.
    pub title: String,
    /// What the window shows.
    pub content: Content,
    /// Where its top left corner goes, or `None` to leave it to the window system.
    pub spot: Option<Spot>,
    /// Initial size.
    pub size: Size,
    /// Whether the user can resize the window.
    pub resizable: bool,
    /// Whether it takes the keyboard when the user clicks it.
    pub focusable: bool,
    /// How it looks.
    pub style: Style,
}

/// Whose a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An app's. It shows as it opens, unless the desk's apps are hidden.
    App,
    /// A module's. It starts hidden, and shows when its module asks. When the user closes it,
    /// the host keeps it open and reports [`HostEvent::CloseRequested`].
    Module,
}

/// How a window looks, beyond its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Whether it has the system's title bar and border.
    pub frame: bool,
    /// Whether it stays above other windows.
    pub always_on_top: bool,
    /// Whether it shows in the taskbar.
    pub taskbar: bool,
}

impl Style {
    /// An ordinary window: framed, in the taskbar, not kept on top.
    pub const NORMAL: Self = Self {
        frame: true,
        always_on_top: false,
        taskbar: true,
    };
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
