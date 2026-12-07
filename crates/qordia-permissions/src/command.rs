//! The IPC commands.

/// An IPC command the platform exposes to apps: the one list of them. The Tauri adapter's
/// build script generates an `allow-<command>` permission for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Command {
    /// List the desk's apps.
    ListApps,
    /// Launch an app.
    LaunchApp,
    /// Connect the window's FDC3 agent proxy to the desktop agent.
    Fdc3Connect,
    /// Send one FDC3 message to the desktop agent.
    Fdc3Post,
    /// Ask the user which app should handle a raised intent.
    Fdc3ChooseIntent,
    /// Close a window: the calling one, as `window.close()` does in a browser, or another.
    CloseWindow,
    /// Give the user's answer to an intent choice the calling module was asked.
    AnswerChoice,
    /// Start or stop asking the user the desk's intent choices, as its resolver module.
    ListenChoices,
    /// Read the calling app's entry in the desk's manifest.
    GetManifest,
    /// Describe the calling window.
    CurrentWindow,
    /// List the open windows the app may control.
    ListWindows,
    /// Move a window.
    MoveWindow,
    /// Resize a window.
    ResizeWindow,
    /// Bring a window to the front.
    FocusWindow,
    /// Put an app's window on a user channel, or on none.
    JoinChannel,
    /// Show or hide the calling module's window.
    ShowWindow,
    /// List the monitors, for a module to place its window.
    ListMonitors,
    /// Show the user a notification.
    CreateNotification,
    /// Start or stop hearing of the notifications to show, as the desk's notification center.
    ListenNotifications,
    /// Show a notification the desk's notification center was given as the operating system's.
    ShowOnSystem,
    /// Describe the calling module, or answer `null` to an app.
    CurrentModule,
    /// List the commands the desk's modules contribute.
    ListCommands,
    /// Start or stop handling one of the calling module's commands.
    ListenCommand,
    /// Run a command that a module contributes.
    RunCommand,
    /// List the dock items the desk's modules contribute.
    ListDockItems,
    /// Read one of the calling module's settings.
    GetSetting,
    /// Give one of the calling module's settings the user's value, or take it back.
    SetSetting,
    /// Hear what happens to the windows the app may control.
    WatchEvents,
    /// Read the value of a state key.
    GetState,
    /// Change the value of a state key.
    SetState,
    /// Delete the value of a state key.
    DeleteState,
    /// Give the state a window gets back when it is restored.
    SaveAppState,
    /// Read the state the window was restored with.
    GetSavedState,
    /// Save the desk as a workspace.
    SaveWorkspace,
    /// Close every window, and open a workspace.
    RestoreWorkspace,
    /// List the saved workspaces.
    ListWorkspaces,
    /// Delete a saved workspace.
    DeleteWorkspace,
    /// Choose the workspace the desk opens with when it has no last session.
    SetDefaultWorkspace,
    /// Get an access token for a service.
    GetToken,
    /// Learn who is signed in.
    GetUser,
    /// Read the state of the user's session.
    GetSession,
    /// Sign the user in.
    SignIn,
    /// Give up a sign-in.
    CancelSignIn,
    /// Sign the user out of the desk.
    SignOut,
}

impl Command {
    /// Every command.
    pub const ALL: [Self; 44] = [
        Self::ListApps,
        Self::LaunchApp,
        Self::Fdc3Connect,
        Self::Fdc3Post,
        Self::Fdc3ChooseIntent,
        Self::CloseWindow,
        Self::AnswerChoice,
        Self::ListenChoices,
        Self::GetManifest,
        Self::CurrentWindow,
        Self::ListWindows,
        Self::MoveWindow,
        Self::ResizeWindow,
        Self::FocusWindow,
        Self::JoinChannel,
        Self::ShowWindow,
        Self::ListMonitors,
        Self::CreateNotification,
        Self::ListenNotifications,
        Self::ShowOnSystem,
        Self::CurrentModule,
        Self::ListCommands,
        Self::ListenCommand,
        Self::RunCommand,
        Self::ListDockItems,
        Self::GetSetting,
        Self::SetSetting,
        Self::WatchEvents,
        Self::GetState,
        Self::SetState,
        Self::DeleteState,
        Self::SaveAppState,
        Self::GetSavedState,
        Self::SaveWorkspace,
        Self::RestoreWorkspace,
        Self::ListWorkspaces,
        Self::DeleteWorkspace,
        Self::SetDefaultWorkspace,
        Self::GetToken,
        Self::GetUser,
        Self::GetSession,
        Self::SignIn,
        Self::CancelSignIn,
        Self::SignOut,
    ];

    /// The command's IPC name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ListApps => "list_apps",
            Self::LaunchApp => "launch_app",
            Self::Fdc3Connect => "fdc3_connect",
            Self::Fdc3Post => "fdc3_post",
            Self::Fdc3ChooseIntent => "fdc3_choose_intent",
            Self::CloseWindow => "close_window",
            Self::AnswerChoice => "answer_choice",
            Self::ListenChoices => "listen_choices",
            Self::GetManifest => "get_manifest",
            Self::CurrentWindow => "current_window",
            Self::ListWindows => "list_windows",
            Self::MoveWindow => "move_window",
            Self::ResizeWindow => "resize_window",
            Self::FocusWindow => "focus_window",
            Self::JoinChannel => "join_channel",
            Self::ShowWindow => "show_window",
            Self::ListMonitors => "list_monitors",
            Self::CreateNotification => "create_notification",
            Self::ListenNotifications => "listen_notifications",
            Self::ShowOnSystem => "show_on_system",
            Self::CurrentModule => "current_module",
            Self::ListCommands => "list_commands",
            Self::ListenCommand => "listen_command",
            Self::RunCommand => "run_command",
            Self::ListDockItems => "list_dock_items",
            Self::GetSetting => "get_setting",
            Self::SetSetting => "set_setting",
            Self::WatchEvents => "watch_events",
            Self::GetState => "get_state",
            Self::SetState => "set_state",
            Self::DeleteState => "delete_state",
            Self::SaveAppState => "save_app_state",
            Self::GetSavedState => "get_saved_state",
            Self::SaveWorkspace => "save_workspace",
            Self::RestoreWorkspace => "restore_workspace",
            Self::ListWorkspaces => "list_workspaces",
            Self::DeleteWorkspace => "delete_workspace",
            Self::SetDefaultWorkspace => "set_default_workspace",
            Self::GetToken => "get_token",
            Self::GetUser => "get_user",
            Self::GetSession => "get_session",
            Self::SignIn => "sign_in",
            Self::CancelSignIn => "cancel_sign_in",
            Self::SignOut => "sign_out",
        }
    }

    /// The command with this IPC name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_found_by_its_own_name() {
        for command in Command::ALL {
            assert_eq!(Command::named(command.name()), Some(command));
        }
        assert_eq!(Command::named("format_disk"), None);
    }
}
