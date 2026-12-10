//! WebView2's environment, made here rather than by wry so that the crash dumps of a desk's
//! webviews stay on this computer, where the runtime collects them, and are not sent to
//! Microsoft.

use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, ThreadId};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT, CreateCoreWebView2EnvironmentWithOptions,
    ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler, ICoreWebView2Environment,
    ICoreWebView2EnvironmentOptions,
};
use webview2_com::{CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler};
use windows_core::{HRESULT, HSTRING, PCWSTR};
use windows_sys::Win32::Foundation::{E_ABORT, E_POINTER};
use windows_sys::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::SystemServices::LOCALE_NAME_MAX_LENGTH;

use crate::error::SysError;

/// The arguments wry gives WebView2 when it makes the environment itself: no mini menu over
/// selected text, and no SmartScreen.
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// A WebView2 environment, made on the thread that runs the windows' messages, to make webviews
/// in there, and that thread.
#[derive(Debug)]
pub struct WebViewEnvironment {
    com: ManuallyDrop<ICoreWebView2Environment>,
    thread: ThreadId,
}

// SAFETY: WebView2 answers calls to an environment on the thread that made it only. Elsewhere this
// type makes none: `com` only adds a reference, which WebView2 counts atomically, for a webview to
// be made in on that thread. It releases its own reference on that thread only (see `Drop`), so
// while it lives, a reference released on another thread is never the last one, which would
// destroy the environment there.
#[allow(unsafe_code)]
unsafe impl Send for WebViewEnvironment {}

impl Drop for WebViewEnvironment {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // Elsewhere, it is left alive until the process ends.
        if thread::current().id() == self.thread {
            // SAFETY: `com` is not used again.
            unsafe { ManuallyDrop::drop(&mut self.com) }
        }
    }
}

impl WebViewEnvironment {
    /// The environment of the webviews that keep their data in `data_folder`, set as wry sets it,
    /// with crash reports kept on this computer. On the thread that runs the windows' messages
    /// only: it runs them while it waits for WebView2.
    ///
    /// # Errors
    ///
    /// [`SysError`] when WebView2 cannot make the environment, as when it is not installed.
    pub fn new(data_folder: &Path) -> Result<Self, SysError> {
        let made = make(data_folder).map_err(|error| SysError {
            call: "CreateCoreWebView2EnvironmentWithOptions",
            code: code(&error),
        })?;
        Ok(Self {
            com: ManuallyDrop::new(made),
            thread: thread::current().id(),
        })
    }

    /// Another reference to the environment, for a webview to be made in, on the thread that made
    /// it. Keep this until then, and drop it there.
    #[must_use]
    pub fn com(&self) -> ICoreWebView2Environment {
        ICoreWebView2Environment::clone(&self.com)
    }
}

/// Makes the environment, running the thread's messages until WebView2 answers.
fn make(data_folder: &Path) -> webview2_com::Result<ICoreWebView2Environment> {
    join_apartment();
    let (made, done) = mpsc::sync_channel(1);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |code, environment| {
            // WebView2 may say it made an environment, but give none.
            let given = code.and_then(|()| environment.ok_or_else(|| HRESULT(E_POINTER).into()));
            // The receiver waits below, so the send cannot fail; if it did, nothing waits.
            made.send(given).ok();
            Ok(())
        },
    ));
    create(data_folder, &options(), &handler)?;
    Ok(webview2_com::wait_with_pump(done)??)
}

/// The `HRESULT` of `error`, or `E_ABORT` when the thread was told to quit before WebView2
/// answered.
fn code(error: &webview2_com::Error) -> u32 {
    match error {
        webview2_com::Error::WindowsError(error) => error.code().0.cast_unsigned(),
        _ => E_ABORT.cast_unsigned(),
    }
}

/// Makes this thread a single-threaded COM apartment, as WebView2 needs, unless it is one already;
/// wry does the same before it makes a webview.
#[allow(unsafe_code)]
fn join_apartment() {
    // SAFETY: no pointer is passed. A thread already in an apartment keeps it, which is all
    // the call can do then, so its result is not needed.
    let _joined =
        unsafe { CoInitializeEx(core::ptr::null(), COINIT_APARTMENTTHREADED.cast_unsigned()) };
}

/// Options as wry sets them, with crash reports kept here.
#[allow(unsafe_code)]
fn options() -> ICoreWebView2EnvironmentOptions {
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the setters only store their values in `options`, which is ours.
    unsafe {
        options.set_additional_browser_arguments(BROWSER_ARGUMENTS.to_owned());
        options.set_are_browser_extensions_enabled(false);
        options.set_language(language());
        options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT);
        options.set_is_custom_crash_reporting_enabled(true);
    }
    options.into()
}

/// Starts making the environment, which `handler` hears of.
#[allow(unsafe_code)]
fn create(
    data_folder: &Path,
    options: &ICoreWebView2EnvironmentOptions,
    handler: &ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
) -> windows_core::Result<()> {
    let folder = HSTRING::from(data_folder);
    // SAFETY: every argument lives until the call returns, and WebView2 holds its own references
    // to the options and the handler for as long as it needs them. The null browser folder asks
    // for the installed runtime, as wry does.
    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, options, handler) }
}

/// The user's language for the interface, such as `en-GB`, as wry finds it.
#[allow(unsafe_code)]
fn language() -> String {
    let mut name = [0_u16; LOCALE_NAME_MAX_LENGTH as usize];
    // SAFETY: no arguments.
    let id = unsafe { GetUserDefaultUILanguage() };
    // SAFETY: `name` holds `LOCALE_NAME_MAX_LENGTH` units, which is all the call writes.
    let written = unsafe {
        LCIDToLocaleName(
            u32::from(id),
            name.as_mut_ptr(),
            LOCALE_NAME_MAX_LENGTH.cast_signed(),
            LOCALE_ALLOW_NEUTRAL_NAMES,
        )
    };
    // `written` counts the NUL, and is 0 on failure.
    let length = usize::try_from(written).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(name.get(..length).unwrap_or_default())
}
