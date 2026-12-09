//! A desk's stable name: its `platform.id`, plus where its manifest came from when that is the
//! network.

use qordia_core::Limit;

use crate::location::Base;

impl Base {
    /// A stable name for the desk: its `platform.id`, plus the origin for a manifest from
    /// the network, so a manifest from another site cannot take over a desk's data.
    ///
    /// The origin is encoded injectively into identifier characters: lowercase letters,
    /// digits and `.` stay, and every other byte (`-` included) becomes `-` and two hex
    /// digits. So `desks-acme.example` and `desks.acme.example` stay apart.
    pub(crate) fn desk_id(&self, platform_id: &str) -> String {
        let url = self.url();
        // A `file:` URL has no port, so a local desk is named by its `platform.id` alone.
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
            return platform_id.to_owned();
        };
        let origin = format!("{}.{host}:{port}", url.scheme());
        format!("{platform_id}.{}", escape(&origin))
    }
}

/// Whether `id` could be a desk's: [`Base::desk_id`] makes no other.
#[must_use]
pub fn is_desk_id(id: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b);
    !id.is_empty() && Limit::DeskIdLength.check(id.len()).is_ok() && id.bytes().all(allowed)
}

/// Lowercase letters, digits and `.` stay; every other byte becomes `-` and two hex digits.
/// No output can come from two inputs, because `-` itself is escaped.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' {
            escaped.push(char::from(byte));
            continue;
        }
        escaped.push('-');
        escaped.extend(hex(byte));
    }
    escaped
}

/// The two lowercase hex digits of `byte`.
pub(crate) fn hex(byte: u8) -> impl Iterator<Item = char> {
    [byte >> 4, byte & 0xf]
        .into_iter()
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::location::testing::{base, local};
    use proptest::prelude::*;
    use url::Url;

    #[test]
    fn desks_from_the_network_are_named_after_their_origin() {
        let id = |url: &str| base(url).desk_id("acme");
        assert_eq!(local().desk_id("acme"), "acme");
        let cases = [
            (
                "https://desks.acme.example/q.json",
                "acme.https.desks.acme.example-3a443",
            ),
            (
                "https://desks-acme.example/q.json",
                "acme.https.desks-2dacme.example-3a443",
            ),
            (
                "https://Desks.Acme.example:8443/q",
                "acme.https.desks.acme.example-3a8443",
            ),
            ("http://[::1]:3000/q.json", "acme.http.-5b-3a-3a1-5d-3a3000"),
        ];
        for (url, expected) in cases {
            assert_eq!(id(url), expected, "{url}");
        }
        assert_ne!(
            id("http://localhost:443/q.json"),
            id("https://localhost/q.json")
        );
    }

    proptest! {
        /// Different hosts never share a desk id.
        #[test]
        fn desk_ids_are_injective(a in "[a-z0-9][a-z0-9.-]{0,10}", b in "[a-z0-9][a-z0-9.-]{0,10}") {
            let parsed = |host: &str| Url::parse(&format!("https://{host}/q.json")).ok();
            if let (Some(x), Some(y)) = (parsed(&a), parsed(&b)) {
                let same_host = x.host_str() == y.host_str();
                let (x, y) = (Base::new(&x).unwrap().desk_id("d"), Base::new(&y).unwrap().desk_id("d"));
                prop_assert_eq!(same_host, x == y);
                prop_assert!(is_desk_id(&x), "{}", x);
            }
        }
    }
}
