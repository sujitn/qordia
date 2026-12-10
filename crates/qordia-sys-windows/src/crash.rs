//! A crash on purpose, for tests of crash reports. Debug builds only.

use core::ptr;

use windows_sys::Win32::System::Diagnostics::Debug::RaiseException;
use windows_sys::Win32::System::SystemServices::EXCEPTION_NONCONTINUABLE;

/// The code of the exception: one that Windows marks as an application's own.
const CRASH: u32 = 0xE051_0001;

/// Ends this process as a crash does: with an exception that nothing handles, which the
/// process's crash handler catches as it would a fault.
#[allow(unsafe_code)]
pub fn crash() {
    // SAFETY: RaiseException takes no pointer here but its arguments, of which there are none, so
    // it reads no memory; a noncontinuable exception never returns to this frame.
    unsafe { RaiseException(CRASH, EXCEPTION_NONCONTINUABLE, 0, ptr::null()) };
}
