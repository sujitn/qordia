//! What a pinned file must hash to, as npm writes it.

use core::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha512};

use crate::desk_id::hex;

const PREFIX: &str = "sha512-";

/// What a pinned file hashes to with SHA-512, written as npm writes `dist.integrity`:
/// `sha512-<base64>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Integrity([u8; 64]);

impl Integrity {
    /// The integrity of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha512::digest(bytes).into())
    }

    /// The integrity `text` writes, or `None` when it is not a sha512 one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digest = STANDARD.decode(text.strip_prefix(PREFIX)?).ok()?;
        digest.try_into().ok().map(Self)
    }

    /// Whether `bytes` hash to it.
    #[must_use]
    pub fn matches(&self, bytes: &[u8]) -> bool {
        Self::of(bytes) == *self
    }

    /// A name for what it pins, short enough for a file or a folder: the first 16 bytes of the
    /// hash in hex. Two files with the same name are told apart by [`Integrity::matches`].
    #[must_use]
    pub fn key(&self) -> String {
        self.0.iter().take(16).flat_map(|&byte| hex(byte)).collect()
    }
}

impl fmt::Display for Integrity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", STANDARD.encode(self.0))
    }
}

impl fmt::Debug for Integrity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_matches_only_the_bytes_it_was_made_from() {
        let pinned = Integrity::of(b"module");
        assert!(pinned.matches(b"module"));
        assert!(!pinned.matches(b"module "));
        assert_eq!(Integrity::parse(&pinned.to_string()), Some(pinned.clone()));
        assert_eq!(pinned.key().len(), 32);
        assert!(pinned.key().bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn only_a_sha512_hash_is_an_integrity() {
        let sha256 = format!("sha256-{}", STANDARD.encode([0u8; 32]));
        let short = format!("{PREFIX}{}", STANDARD.encode([0u8; 32]));
        for text in [
            sha256.as_str(),
            short.as_str(),
            "sha512-not base64",
            "",
            "sha512-",
        ] {
            assert_eq!(Integrity::parse(text), None, "{text}");
        }
    }
}
