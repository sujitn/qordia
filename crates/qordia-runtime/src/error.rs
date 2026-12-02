//! The runtime's one error type.

use qordia_core::{AppId, Classify, ErrorCode};
use qordia_windows::{HostError, WindowError};

/// Why a runtime command failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeError {
    /// The manifest has no app with this id.
    #[error("the manifest has no app `{0}`")]
    UnknownApp(AppId),
    /// The window registry refused: a window cap, an unknown instance, or a window that is
    /// still opening.
    #[error(transparent)]
    Window(#[from] WindowError),
    /// The window host refused the request.
    #[error(transparent)]
    Host(#[from] HostError),
}

impl Classify for RuntimeError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::UnknownApp(_) => ErrorCode::NotFound,
            Self::Window(error) => error.code(),
            Self::Host(_) => ErrorCode::Unavailable,
        }
    }
}
