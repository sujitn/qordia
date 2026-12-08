//! Windows system calls that no safe crate wraps, behind a safe API (ADR 0010).

#[cfg(windows)]
mod app_bar;

#[cfg(windows)]
pub use app_bar::{AppBar, Edge, Rect};
