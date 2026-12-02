//! The error model. Each crate owns one `thiserror` enum and implements [`Classify`] for it;
//! the runtime turns any classified error into the public `qordia_types::PlatformError`.

use crate::limits::Limit;

/// Stable error category, generated from `schemas/error.v1.json`.
pub use qordia_types::ErrorCode;

/// Maps a crate error onto the one public [`ErrorCode`].
pub trait Classify {
    /// The public category of this error.
    fn code(&self) -> ErrorCode;
}

/// Why a raw string is not a valid id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdRejection {
    /// The string is empty.
    Empty,
    /// The string contains a character outside visible ASCII.
    ForbiddenChar(char),
    /// The string starts or ends with a character that is not allowed there.
    Edge(char),
}

impl core::fmt::Display for IdRejection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("it is empty"),
            Self::ForbiddenChar(c) => write!(f, "it contains the forbidden character {c:?}"),
            Self::Edge(c) => write!(f, "it starts or ends with {c:?}"),
        }
    }
}

/// Errors raised by `qordia-core` primitives.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    /// A value went above one of the hard caps in [`Limit`].
    #[error("{limit} limit exceeded: {actual} is above the maximum of {max}")]
    LimitExceeded {
        /// Which cap was hit.
        limit: Limit,
        /// The cap.
        max: usize,
        /// The rejected value.
        actual: usize,
    },
    /// A bounded queue was full.
    #[error("queue is full (capacity {capacity})")]
    QueueFull {
        /// The queue's fixed capacity.
        capacity: usize,
    },
    /// A raw string was rejected as an id.
    #[error("invalid {kind} id: {reason}")]
    InvalidId {
        /// The id kind, from `IdKind::NAME`.
        kind: &'static str,
        /// Why it was rejected.
        reason: IdRejection,
    },
    /// A bounded collection was asked for zero capacity.
    #[error("capacity must be at least 1")]
    ZeroCapacity,
}

impl Classify for CoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::LimitExceeded { .. } | Self::QueueFull { .. } => ErrorCode::LimitExceeded,
            Self::InvalidId { .. } | Self::ZeroCapacity => ErrorCode::InvalidInput,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_classify_onto_public_codes() {
        let cases = [
            (
                CoreError::LimitExceeded {
                    limit: Limit::Modules,
                    max: 64,
                    actual: 65,
                },
                ErrorCode::LimitExceeded,
            ),
            (
                CoreError::QueueFull { capacity: 4 },
                ErrorCode::LimitExceeded,
            ),
            (
                CoreError::InvalidId {
                    kind: "app",
                    reason: IdRejection::Empty,
                },
                ErrorCode::InvalidInput,
            ),
            (CoreError::ZeroCapacity, ErrorCode::InvalidInput),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "{error}");
        }
    }

    #[test]
    fn messages_name_the_problem() {
        let error = CoreError::InvalidId {
            kind: "app",
            reason: IdRejection::ForbiddenChar(' '),
        };
        assert_eq!(
            error.to_string(),
            "invalid app id: it contains the forbidden character ' '"
        );
        let error = CoreError::LimitExceeded {
            limit: Limit::IdLength,
            max: 256,
            actual: 300,
        };
        assert_eq!(
            error.to_string(),
            "id_length limit exceeded: 300 is above the maximum of 256"
        );
    }
}
