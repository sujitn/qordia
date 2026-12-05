//! Text in the state service's URLs, such as keys: base64url of its UTF-8 without padding, so no
//! router, proxy or firewall rewrites a slash or a dot in it.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// `text` as one segment of a URL.
#[must_use]
pub fn to_segment(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(text)
}

/// The text in `segment`, if it is what [`to_segment`] makes of some text. No other spelling of
/// the same bytes is.
#[must_use]
pub fn from_segment(segment: &str) -> Option<String> {
    let bytes = URL_SAFE_NO_PAD.decode(segment).ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_segment_has_no_character_that_urls_change() {
        assert_eq!(to_segment("app/chart/ü"), "YXBwL2NoYXJ0L8O8");
        assert_eq!(to_segment(".."), "Li4");
        assert_eq!(from_segment("Li4").as_deref(), Some(".."));
    }

    #[test]
    fn only_one_spelling_is_read() {
        // Padding, the other alphabet, a lone character, unused bits that are set, and bytes
        // that are no UTF-8.
        for segment in ["Li4=", "+/8", "L", "Li5", "_w", "Li 4"] {
            assert_eq!(from_segment(segment), None, "{segment}");
        }
    }

    proptest! {
        #[test]
        fn any_text_comes_back(text in any::<String>()) {
            let segment = to_segment(&text);
            prop_assert!(segment.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)));
            prop_assert_eq!(from_segment(&segment), Some(text));
        }
    }
}
