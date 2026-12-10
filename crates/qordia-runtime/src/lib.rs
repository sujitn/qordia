//! The application layer: use cases (launch and close apps, load the manifest, drive the FDC3
//! desktop agent) over the domain crates and their ports.
//!
//! It may do file I/O and use an async runtime, but reaches the network, the window system,
//! app pages, the sign-in provider and the time only through ports.
//!
//! It also compiles to WebAssembly, for `@qordia/testing`, without finding and loading the
//! manifest: those need files.
#![forbid(unsafe_code)]

mod activity;
mod error;
mod events;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
#[cfg(not(target_arch = "wasm32"))]
mod files;
#[cfg(not(target_arch = "wasm32"))]
mod folders;
#[cfg(not(target_arch = "wasm32"))]
mod icons;
#[cfg(not(target_arch = "wasm32"))]
mod load;
#[cfg(not(target_arch = "wasm32"))]
mod pinned;
#[cfg(not(target_arch = "wasm32"))]
mod policy;
mod reloading;
mod runtime;
#[cfg(not(target_arch = "wasm32"))]
mod startup;
mod state;

pub use error::{RuntimeError, to_platform_error};
pub use events::{Event, EventSink, Hotkeys, SystemNotifier};
#[cfg(not(target_arch = "wasm32"))]
pub use files::{ReadError, inside, read_file};
#[cfg(not(target_arch = "wasm32"))]
pub use load::{
    Fetch, FetchError, Fetched, LoadError, ModuleFolders, Oversight, load_bytes, load_manifest,
    load_modules, manifest_bytes,
};
#[cfg(not(target_arch = "wasm32"))]
pub use pinned::forget_unpinned;
#[cfg(not(target_arch = "wasm32"))]
pub use policy::{admit_runtime, read_policy};
pub use runtime::{AUDIT_WAIT, Answer, Caller, Chosen, Ports, Reply, Runtime, TICK};
#[cfg(not(target_arch = "wasm32"))]
pub use startup::{
    ManifestSource, StartupError, dev_flag, diagnostics_file, manifest_source, sign_in_link,
};
pub use state::{StateService, StateSync};
