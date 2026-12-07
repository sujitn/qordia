//! The runtime's one error type.

use core::fmt::Display;

use qordia_auth::AuthError;
use qordia_core::{AppId, Classify, CoreError, ErrorCode, Limit};
use qordia_fdc3::Rejection;
use qordia_manifest::Permission;
use qordia_modules::ModuleId;
use qordia_permissions::{Command, Denied};
use qordia_types::PlatformError;
use qordia_windows::{HostError, WindowError};
use qordia_workspace::{Key, StoreError};

/// Why a runtime command failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeError {
    /// The manifest has no app with this id.
    #[error("the manifest has no app `{0}`")]
    UnknownApp(AppId),
    /// A malformed id, or a cap from [`Limit`].
    #[error(transparent)]
    Core(#[from] CoreError),
    /// The window registry refused: a window cap, an unknown instance, or a window that is
    /// still opening.
    #[error(transparent)]
    Window(#[from] WindowError),
    /// The window host refused the request.
    #[error(transparent)]
    Host(#[from] HostError),
    /// The desktop agent refused an input, such as a malformed FDC3 message.
    #[error(transparent)]
    Agent(#[from] Rejection),
    /// There is no token, or no sign-in.
    #[error(transparent)]
    Auth(#[from] AuthError),
    /// State or a layout cannot be read or saved.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The manifest has no `auth` section.
    #[error("users do not sign in to this desk")]
    NoSignIn,
    /// The caller may not do what it asked.
    #[error(transparent)]
    Denied(#[from] Denied),
    /// Only an app's page may call this.
    #[error("only an app's page can call `{}`", .0.name())]
    NotAnApp(Command),
    /// A module granted a permission that only one module of the desk uses, the first granted
    /// it, which is another.
    #[error("only module `{holder}`, the first granted `{permission}`, uses it on this desk")]
    NotTheHolder {
        /// The module that uses it.
        holder: ModuleId,
        /// The permission.
        permission: Permission,
    },
    /// Only a desk started with `--dev` may be inspected.
    #[error("`desk.inspect` works only on a desk started with `--dev`")]
    NotDev,
    /// No module of the desk contributes a command with this id.
    #[error("no module of the desk contributes the command `{0}`")]
    NoCommand(String),
    /// A module may handle only the commands it contributes.
    #[error("`{command}` is module `{owner}`'s command, and only it handles it")]
    NotOwnCommand {
        /// The command.
        command: String,
        /// The module that contributes it.
        owner: ModuleId,
    },
    /// The module declares no setting with this name.
    #[error("module `{module}` declares no setting `{setting}`")]
    NoSetting {
        /// The module.
        module: ModuleId,
        /// The setting.
        setting: String,
    },
    /// The module runs no interceptor with this id on the desk.
    #[error(
        "module `{module}` runs no interceptor `{interceptor}` on this desk: list it under \
         `contributes.interceptors` in its qordia-module.json; past the desk's first {most}, an \
         interceptor is left out",
        most = Limit::InterceptorsPerChain.max()
    )]
    NoInterceptor {
        /// The module.
        module: ModuleId,
        /// The interceptor's id.
        interceptor: String,
    },
    /// The command's module does not handle it now: its page has not loaded, or it never asked.
    #[error("module `{module}` does not handle `{command}` now")]
    NotHandled {
        /// The module.
        module: ModuleId,
        /// The command.
        command: String,
    },
    /// The arguments of a call do not fit its command.
    #[error("{0}")]
    BadCall(String),
    /// The runtime is still starting.
    #[error("the desk is still starting")]
    Starting,
    /// The window a call waited for closed before it opened.
    #[error("the window closed before it opened")]
    NeverOpened,
    /// Nobody saved a workspace under this name.
    #[error("there is no workspace `{}`", .0.as_str())]
    NoWorkspace(Key),
    /// The desk's windows are opening or closing, so it cannot be saved, and no other may open.
    #[error("the desk's windows are opening or closing")]
    Unsettled,
    /// The window a call waited for has not opened in time.
    #[error("the window has not opened in time")]
    OpenTimeout,
}

impl Classify for RuntimeError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::UnknownApp(_)
            | Self::NoSignIn
            | Self::NoWorkspace(_)
            | Self::NoCommand(_)
            | Self::NoSetting { .. }
            | Self::NoInterceptor { .. } => ErrorCode::NotFound,
            Self::Unsettled => ErrorCode::Conflict,
            Self::Auth(error) => error.code(),
            Self::Core(error) => error.code(),
            Self::Store(error) => error.code(),
            Self::Window(error) => error.code(),
            Self::Host(_) | Self::Starting | Self::NeverOpened | Self::NotHandled { .. } => {
                ErrorCode::Unavailable
            }
            Self::Agent(rejection) => rejection.code(),
            Self::Denied(denied) => denied.code(),
            Self::NotAnApp(_)
            | Self::NotTheHolder { .. }
            | Self::NotOwnCommand { .. }
            | Self::NotDev => ErrorCode::PermissionDenied,
            Self::BadCall(_) => ErrorCode::InvalidInput,
            Self::OpenTimeout => ErrorCode::Timeout,
        }
    }
}

/// The public form of any classified error: its code, and its message cut to
/// [`Limit::ErrorMessageChars`] characters. Every error that crosses a boundary goes
/// through here.
pub fn to_platform_error(error: &(impl Classify + Display)) -> PlatformError {
    PlatformError {
        code: error.code(),
        message: Limit::ErrorMessageChars.cut(&error.to_string()),
        details: serde_json::Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error whose message is `len` characters long.
    struct Long(usize);

    impl Display for Long {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str(&"é".repeat(self.0))
        }
    }

    impl Classify for Long {
        fn code(&self) -> ErrorCode {
            ErrorCode::Internal
        }
    }

    #[test]
    fn errors_keep_their_code_and_message() {
        let error = RuntimeError::UnknownApp(AppId::parse("chart").unwrap());
        let public = to_platform_error(&error);
        assert_eq!(public.code, ErrorCode::NotFound);
        assert_eq!(public.message, "the manifest has no app `chart`");
    }

    #[test]
    fn the_schema_documents_the_same_limit() {
        let schema = include_str!("../../../schemas/error.v1.json");
        let documented = format!("at most {} characters", Limit::ErrorMessageChars.max());
        assert!(
            schema.contains(&documented),
            "schemas/error.v1.json must say {documented:?}"
        );
    }

    #[test]
    fn messages_are_cut_at_the_character_limit() {
        let max = Limit::ErrorMessageChars.max();
        assert_eq!(to_platform_error(&Long(max)).message.chars().count(), max);
        let cut = to_platform_error(&Long(max + 1));
        assert_eq!(
            (cut.code, cut.message.chars().count()),
            (ErrorCode::Internal, max)
        );
    }
}
