//! What a failed system call reports.

use core::fmt;

/// A system call that failed, and the code it gave: a Win32 error or an `HRESULT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SysError {
    /// The call that failed.
    pub call: &'static str,
    /// Its code.
    pub code: u32,
}

impl SysError {
    /// The error `call` has just left on this thread.
    pub(crate) fn last(call: &'static str) -> Self {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        Self {
            call,
            code: code.cast_unsigned(),
        }
    }

    /// `call` was not made, as an argument it would take holds a NUL.
    pub(crate) const fn nul(call: &'static str) -> Self {
        /// `ERROR_INVALID_PARAMETER`.
        const INVALID_PARAMETER: u32 = 87;
        Self {
            call,
            code: INVALID_PARAMETER,
        }
    }
}

impl fmt::Display for SysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed with {:#x}", self.call, self.code)
    }
}

impl std::error::Error for SysError {}
