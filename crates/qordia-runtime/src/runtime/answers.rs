//! What calls answer with.

use qordia_auth::AccessToken;
use qordia_types::desk_snapshot_v1::DeskSnapshot;
use qordia_types::fdc3::AppMetadata;
use qordia_types::monitor_v1::Monitor;
use qordia_types::session_v1::SessionState;
use qordia_types::windows_v1 as wire;
use qordia_types::{
    CommandInfo, DockItemInfo, ModuleInfo, PlatformError, User, WorkspaceInfo, manifest_v1,
};
use serde::{Serialize, Serializer};
use serde_json::Value;

use super::choosing::Chosen;

/// What a call answers with, as JSON.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Answer {
    /// `null`: the runtime has passed it on. What comes of it arrives as a message or an event.
    Passed,
    /// `list_apps`.
    Apps(Vec<AppMetadata>),
    /// `get_manifest`.
    Manifest(Box<manifest_v1::App>),
    /// `launch_app` and `current_window`.
    Window(wire::WindowInfo),
    /// `list_windows`.
    Windows(Vec<wire::WindowInfo>),
    /// `get_token`.
    Token(#[serde(serialize_with = "expose")] AccessToken),
    /// `get_user`.
    User(User),
    /// `get_session`: `null` on a desk users do not sign in to.
    Session(Option<SessionState>),
    /// `get_state` and `get_saved_state`: `null` when there is none.
    Value(Option<Value>),
    /// `list_workspaces`.
    Workspaces(Vec<WorkspaceInfo>),
    /// `current_module`: `null` for an app.
    Module(Option<ModuleInfo>),
    /// `list_monitors`, the primary one first.
    Monitors(Vec<Monitor>),
    /// `fdc3_choose_intent`: `null` when the user cancelled.
    Choice(Option<Chosen>),
    /// `create_notification`: the notification's id.
    Notification(String),
    /// `show_on_system`: whether the operating system shows it; `reserve_edge`: whether the desk
    /// keeps strips along the edges of the screen at all.
    Whether(bool),
    /// `list_commands`.
    Commands(Vec<CommandInfo>),
    /// `list_dock_items`.
    DockItems(Vec<DockItemInfo>),
    /// `inspect_desk`.
    Desk(Box<DeskSnapshot>),
}

/// Writes a token, for the app that asked for it.
fn expose<S: Serializer>(token: &AccessToken, out: S) -> Result<S::Ok, S::Error> {
    out.serialize_str(token.expose())
}

/// Takes the answer to a call.
pub type Reply = Box<dyn FnOnce(Result<Answer, PlatformError>) + Send>;
