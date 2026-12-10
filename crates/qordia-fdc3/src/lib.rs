//! FDC3 3.0 desktop agent (channels, intents, routing, resolution) behind a `Transport` port.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The agent speaks the
//! FDC3 Desktop Agent Communication Protocol. [`Agent::handle`] takes one [`Input`], such as a
//! message an app instance sent, and returns an [`Outbox`] of messages for the runtime to
//! deliver through a [`Transport`].
#![forbid(unsafe_code)]

mod agent;
mod apps;
mod channel;
mod channels;
mod codec;
mod connection;
mod context_types;
mod contexts;
mod delivery;
mod directory;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod holding;
mod inspect;
mod intents;
mod outbox;
mod private;
mod raise;
mod resolve;
mod results;
mod turn;
mod user;
mod waiting;
mod workspace;

pub use agent::{Agent, Input, Rejection};
pub use codec::{AgentMessage, request_type, summary};
pub use directory::{Directory, app_metadata};
pub use holding::{Held, Ticket};
pub use outbox::{Close, Delivered, Launch, Outbox, Transport};
