//! Bytes as hex.

/// `bytes` as lowercase hex, two digits a byte, as digests are written.
///
/// ```
/// assert_eq!(qordia_core::hex(&[0x0f, 0xa0]), "0fa0");
/// ```
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0xf])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}
