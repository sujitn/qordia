//! Types generated from the JSON Schemas in `schemas/`, the single source of truth.
//!
//! Nothing here is written by hand except this file's re-exports. Regenerate with
//! `cargo xtask codegen`; `cargo xtask check codegen` fails when the output is stale.
#![forbid(unsafe_code)]

pub mod generated;

pub use generated::error_v1::{ErrorCode, PlatformError, PlatformErrorMessage};
pub use generated::platform_manifest_v1 as manifest_v1;
