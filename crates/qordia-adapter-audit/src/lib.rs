//! The audit file of a desk's runtime, who and where its records come from, and what its
//! processes use, for metrics.
//!
//! Adapter crate: implements ports and holds no business rules.
#![forbid(unsafe_code)]

mod file;
mod origin;
mod processes;

pub use file::AuditFile;
pub use origin::origin;
pub use processes::Processes;
