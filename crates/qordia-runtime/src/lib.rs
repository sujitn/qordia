//! The application layer: use cases (launch and close apps, load the manifest) over the
//! domain crates and their ports.
//!
//! It may do file I/O and use an async runtime, but reaches the network and the window
//! system only through ports (`Fetch`, `WindowHost`, `EventSink`).
#![forbid(unsafe_code)]

mod error;
mod events;
mod load;
mod runtime;
mod startup;

pub use error::{RuntimeError, to_platform_error};
pub use events::{Event, EventSink};
pub use load::{
    Fetch, FetchError, Fetched, LoadError, ReadError, load_bytes, load_manifest, read_file,
};
pub use runtime::{Ports, Runtime};
pub use startup::{ManifestSource, StartupError, manifest_source};
