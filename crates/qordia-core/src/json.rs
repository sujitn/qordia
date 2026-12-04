//! Measuring JSON.

use std::io;

use serde::Serialize;

/// The length of `value` as JSON, counted without building the text.
#[must_use]
pub fn json_length(value: &impl Serialize) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Writing a JSON value into a counter cannot fail; a failure counts as too large.
    serde_json::to_writer(&mut count, value).map_or(usize::MAX, |()| count.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_as_long_as_its_text() {
        let text = r#"["é\n","b"]"#;
        assert_eq!(json_length(&["é\n", "b"]), text.len());
        assert_eq!(json_length(&()), "null".len());
    }
}
