//! UTF-16 strings to and from the system.

use windows_sys::Win32::Foundation::GlobalFree;

/// The longest string the system hands back that is read, in UTF-16 units.
const MOST_UNITS: usize = 1 << 16;

/// `text` with a NUL after it, or `None` when it holds one already.
pub(crate) fn wide(text: &str) -> Option<Vec<u16>> {
    if text.contains('\0') {
        return None;
    }
    Some(text.encode_utf16().chain([0]).collect())
}

/// The string at `pointer`, which the system made with `GlobalAlloc` for us to free, and frees
/// it. `None` when the pointer is null, or the string is longer than [`MOST_UNITS`].
pub(crate) fn take_global(pointer: *mut u16) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    let text = read(pointer);
    free(pointer);
    text
}

#[allow(unsafe_code)]
fn read(pointer: *mut u16) -> Option<String> {
    let mut length = 0;
    while length < MOST_UNITS {
        // SAFETY: the system wrote a NUL-terminated string at `pointer`, and no unit past its NUL
        // is read, as the loop stops there.
        if unsafe { *pointer.add(length) } == 0 {
            // SAFETY: the `length` units before the NUL are part of that string.
            let units = unsafe { core::slice::from_raw_parts(pointer, length) };
            return Some(String::from_utf16_lossy(units));
        }
        length += 1;
    }
    None
}

#[allow(unsafe_code)]
fn free(pointer: *mut u16) {
    // SAFETY: the system allocated `pointer` with `GlobalAlloc` for the caller to free, and it is
    // freed once, here, after the last read.
    unsafe { GlobalFree(pointer.cast()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_string_ends_with_one_nul_and_holds_none() {
        assert_eq!(wide("ab"), Some(vec![97, 98, 0]));
        assert_eq!(wide("a\0b"), None);
    }

    #[test]
    fn no_string_is_none() {
        assert_eq!(take_global(core::ptr::null_mut()), None);
    }
}
