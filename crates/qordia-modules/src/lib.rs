//! Modules: what each one is and contributes ([`parse`] reads its `qordia-module.json`), the
//! desk's [`Registry`] of them, which merges their contributions in the desk's order, the
//! interceptor [`Chain`] that each message passes before it is delivered, and the desk's
//! [`Interception`] of messages by the interceptors that listen.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The runtime loads the
//! files and keeps the time.
#![forbid(unsafe_code)]

mod chain;
mod contributions;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod id;
mod interception;
mod module;
mod registry;
mod resolve;
mod settings;

pub use chain::{
    CHAIN_BUDGET, Chain, Expired, Outcome, STOP_TIMEOUT, STRIKES, Step, Stop, Strikes, Verdict,
};
pub use contributions::{Command, Contributions, DockItem, image_type};
pub use id::ModuleId;
pub use interception::{Interception, Question, TimedOut};
pub use module::{MANIFEST_FILE, Module, Window, parse};
pub use qordia_types::module_manifest_v1::{
    InterceptionPoint, Interceptor, NotificationAction, Setting,
};
pub use registry::{Contributed, Listed, Loaded, Problem, Registry};
pub use resolve::admits;
