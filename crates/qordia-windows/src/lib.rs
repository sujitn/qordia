//! The window registry, and where windows are, behind the `WindowHost` port.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The registry is a
//! state machine driven by what the host reports; [`WindowHost`] is how the runtime asks
//! for windows.
#![forbid(unsafe_code)]

mod edge;
mod geometry;
mod host;
mod monitor;
mod registry;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

use qordia_core::{Classify, CoreError, ErrorCode, InstanceId};

pub use edge::{Strip, along};
pub use geometry::{Corner, Position, Size};
pub use host::{
    Content, HostError, HostEvent, Kind, Spot, Style, WindowHost, WindowSpec, WindowState,
};
pub use monitor::{Area, Monitor, bring_back, fitted, locate, restore};
pub use registry::{Change, Window, WindowRegistry};

/// Errors from the window registry and window geometry.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WindowError {
    /// A cap from `qordia_core::Limit` was hit.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// The id source repeated an instance id that is still in use.
    #[error("instance {0} is already in use")]
    DuplicateInstance(InstanceId),
    /// No window is opening or open for the instance.
    #[error("no window is open for instance {0}")]
    UnknownInstance(InstanceId),
    /// The window is still opening.
    #[error("instance {0} is still opening")]
    StillOpening(InstanceId),
    /// The host reported that an open window opened again or failed to open.
    #[error("instance {0} is already open")]
    IllegalTransition(InstanceId),
    /// A window size outside [`Size::min`] of its window's kind and [`Size::MAX`].
    #[error(
        "window size {width}x{height} is outside {}x{} to {}x{}",
        .min.width(), .min.height(), Size::MAX.width(), Size::MAX.height()
    )]
    SizeOutOfRange {
        /// The requested width.
        width: i64,
        /// The requested height.
        height: i64,
        /// The smallest size for the window's kind.
        min: Size,
    },
    /// A strip along an edge of the screen deeper than [`Strip::MAX_THICKNESS`].
    #[error("a strip {0} pixels deep is deeper than {max}", max = Strip::MAX_THICKNESS)]
    ThicknessOutOfRange(u64),
    /// A window position no desktop has.
    #[error("window position {x},{y} is too far from the desktop")]
    PositionOutOfRange {
        /// The requested left edge.
        x: i64,
        /// The requested top edge.
        y: i64,
    },
}

impl Classify for WindowError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Core(error) => error.code(),
            Self::DuplicateInstance(_) | Self::IllegalTransition(_) => ErrorCode::Internal,
            Self::UnknownInstance(_) => ErrorCode::NotFound,
            Self::StillOpening(_) => ErrorCode::Conflict,
            Self::SizeOutOfRange { .. }
            | Self::PositionOutOfRange { .. }
            | Self::ThicknessOutOfRange(_) => ErrorCode::InvalidInput,
        }
    }
}
