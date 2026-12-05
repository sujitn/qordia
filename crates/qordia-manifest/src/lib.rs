//! The platform manifest (`qordia.json`). [`parse`] turns its text into a checked
//! [`Manifest`]: typed ids, resolved locations and validated sizes, or every problem found,
//! each with its JSON path and a fix.
//!
//! Domain crate: pure Rust with no I/O. The caller reads the file or fetches the URL and
//! passes the text with the location it came from.
#![forbid(unsafe_code)]

mod apps;
mod auth;
mod check;
mod decode;
mod error;
mod intents;
mod listing;
mod location;
mod model;
mod state;

use url::Url;

pub use error::{Issue, ManifestError};
pub use location::{NetworkRefusal, check_network, is_desk_id};
pub use model::{
    App, AppSource, Auth, Listing, Manifest, Platform, RemoteState, State, Workspace, WorkspaceId,
    WorkspaceKind,
};
pub use qordia_types::manifest_v1::{LocalMode, Permission};

/// Parses and checks a manifest that was loaded from `location`, a `file:` URL or a network
/// URL. `bytes` is UTF-8, with or without a byte-order mark. Relative paths and URLs in it
/// resolve against `location`.
///
/// # Errors
///
/// [`ManifestError`] listing what is wrong: too large, not UTF-8, invalid JSON, a field that
/// does not match the schema, or a value that fails a check (such as a duplicate `appId`,
/// plain http to a remote host, or a bundle outside the manifest's folder).
pub fn parse(bytes: &[u8], location: &Url) -> Result<Manifest, ManifestError> {
    let base = location::Base::new(location)?;
    let record = decode::decode(bytes)?;
    check::check(&record, &base)
}
