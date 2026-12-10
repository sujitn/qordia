//! The audit file of a desk's runtime, and who and where its records come from.
//!
//! Adapter crate: implements ports and holds no business rules.
#![forbid(unsafe_code)]

mod file;
mod origin;

pub use file::AuditFile;
pub use origin::origin;
