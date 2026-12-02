//! The application layer: use cases (launch and close apps, load the manifest, drive the FDC3
//! desktop agent) over the domain crates and their ports.
//!
//! It may do file I/O and use an async runtime, but reaches the network, the window system,
//! app pages and the time only through ports (`Fetch`, `WindowHost`, `EventSink`,
//! `Transport`, `Clock`).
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
pub use runtime::{FDC3_TICK, IntentChoice, Ports, Runtime};
pub use startup::{ManifestSource, StartupError, manifest_source};
