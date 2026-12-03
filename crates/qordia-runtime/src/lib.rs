//! The application layer: use cases (launch and close apps, load the manifest, drive the FDC3
//! desktop agent) over the domain crates and their ports.
//!
//! It may do file I/O and use an async runtime, but reaches the network, the window system,
//! app pages and the time only through ports (`Fetch`, `WindowHost`, `EventSink`,
//! `Transport`, `Clock`).
//!
//! It also compiles to WebAssembly, for `@qordia/testing`, without finding and loading the
//! manifest: those need files.
#![forbid(unsafe_code)]

mod error;
mod events;
#[cfg(not(target_arch = "wasm32"))]
mod load;
mod runtime;
#[cfg(not(target_arch = "wasm32"))]
mod startup;

pub use error::{RuntimeError, to_platform_error};
pub use events::EventSink;
#[cfg(not(target_arch = "wasm32"))]
pub use load::{
    Fetch, FetchError, Fetched, LoadError, ReadError, load_bytes, load_manifest, read_file,
};
pub use runtime::{Answer, AppSummary, Caller, IntentChoice, Ports, Reply, Runtime, TICK};
#[cfg(not(target_arch = "wasm32"))]
pub use startup::{ManifestSource, StartupError, manifest_source};
