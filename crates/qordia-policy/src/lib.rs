//! Machine policy: what IT allows Qordia to do on a computer, set by Group Policy, an MDM profile
//! or `/etc/qordia/policy.json` (`schemas/policy.v1.json`). [`Policies::parse`] reads what each
//! [`Level`] sets, and its methods decide what a desk may do.
//!
//! Each decision asks every level, and allows only what all of them allow, so a lower level can
//! only narrow a higher one, and the desk's manifest and the user's choices only narrow policy. A
//! setting a level leaves out allows everything it covers. A value that cannot be read counts as
//! the strictest the setting can be, and is reported.
//!
//! Domain crate: pure Rust with no I/O. A [`PolicySource`] adapter reads the policy.
#![forbid(unsafe_code)]

mod decide;
mod error;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod jws;
mod prefix;
mod settings;
mod telemetry;

use serde_json::Value;

pub use decide::{ModuleOrigin, Policies};
pub use error::{Level, PolicyError, Refusal};
pub use telemetry::{AuditDestination, TelemetryMode, TelemetryPolicy};

/// The policy each level sets: its settings as a JSON object in the shape of
/// `schemas/policy.v1.json`, such as `{"DevToolsEnabled": false}`, or `None` when it sets none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    /// The computer's policy.
    pub machine: Option<Value>,
    /// The signed-in user's policy.
    pub user: Option<Value>,
}

/// Where policy comes from: the registry, a configuration profile or a file. Port.
pub trait PolicySource {
    /// The policy of every level.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Unreadable`] when a level's policy is there but cannot be read: then
    /// nothing it might refuse can be allowed, so Qordia does not start.
    fn read(&self) -> Result<Read, PolicyError>;
}
