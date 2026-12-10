//! The audit file and the log of a desk's runtime, who and where its records come from, what its
//! processes use, for metrics, and the dumps its crashes leave.
//!
//! Adapter crate: implements ports and holds no business rules.
#![forbid(unsafe_code)]

mod crashes;
mod file;
mod log;
mod origin;
mod processes;
mod rotating;

pub use crashes::{CrashWatch, Crashes, run_crash_watcher, sent, watch_for_crashes};
pub use file::AuditFile;
pub use log::LogFile;
pub use origin::origin;
pub use processes::Processes;
