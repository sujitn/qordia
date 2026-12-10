//! Windows system calls that no safe crate wraps, behind a safe API (ADR 0010).

#[cfg(windows)]
mod app_bar;
#[cfg(all(windows, debug_assertions))]
mod crash;
#[cfg(windows)]
mod error;
#[cfg(windows)]
mod negotiate;
#[cfg(windows)]
mod proxy;
#[cfg(windows)]
mod webview;
#[cfg(windows)]
mod wide;

#[cfg(windows)]
pub use app_bar::{AppBar, Edge, Rect};
#[cfg(all(windows, debug_assertions))]
pub use crash::crash;
#[cfg(windows)]
pub use error::SysError;
#[cfg(windows)]
pub use negotiate::{Negotiate, Package};
#[cfg(windows)]
pub use proxy::{ProxySettings, pac_answer, proxy_settings};
#[cfg(windows)]
pub use webview::WebViewEnvironment;
