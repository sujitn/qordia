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
mod desk_id;
mod error;
mod hotkey;
mod integrity;
mod intents;
mod listing;
mod location;
mod model;
mod modules;
mod place;
mod state;

use url::Url;

pub use apps::{for_modules_only, window_size};
pub use check::{is_lowercase_name, key_path, not_blank, short_name, within};
pub use decode::decode;
pub use desk_id::is_desk_id;
pub use error::{Issue, Issues, ManifestError};
pub use hotkey::{Hotkey, hotkey_keys};
pub use integrity::Integrity;
pub use intents::{check_contexts, check_intents};
pub use location::{Base, NetworkRefusal, check_network, is_loadable};
pub use model::{
    App, AppSource, Auth, Listing, Manifest, ModuleEntry, ModuleSource, Platform, RemoteState,
    Roles, State, Workspace, WorkspaceId, WorkspaceKind,
};
pub use modules::{FIRST_PARTY, INSPECTOR};
pub use place::{hides_separator, inside};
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
    let record = decode::decode(bytes, decode::SCHEMA)?;
    check::check(&record, &base, bytes)
}

/// The JSON of a manifest, read as [`parse`] reads it, but not checked.
///
/// # Errors
///
/// [`Issue`] when it is too large, not UTF-8, or not JSON.
pub fn json(bytes: &[u8]) -> Result<serde_json::Value, Issue> {
    decode::decode(bytes, decode::SCHEMA)
}
