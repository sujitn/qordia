//! Keeps secrets out of logs.

use std::io::{self, Write};

const REDACTED: &str = "[redacted]";

/// The longest word left in: a UUID, such as an instance id.
const LONGEST: usize = 36;

/// Writes lines of a log to `W` without the secrets in them.
pub struct Clean<W>(pub W);

impl<W: Write> Write for Clean<W> {
    /// `line` must be a whole one, so no secret is split.
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let clean = redact(&String::from_utf8_lossy(line));
        self.0.write_all(clean.as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// `text` without the words that look like tokens, being longer than a UUID, and without the
/// values of `code=` and of anything whose name ends in `token`.
///
/// ```
/// use qordia_core::redact;
///
/// assert_eq!(redact("GET /callback?code=Splx&x=1"), "GET /callback?code=[redacted]&x=1");
/// ```
#[must_use]
pub fn redact(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    // Whether the next word is a secret, whatever it looks like.
    let mut secret = false;
    // Each turn takes a word or a gap off `rest`.
    while !rest.is_empty() {
        let (word, after) = split(rest, |c| !in_word(c));
        let (gap, next) = split(after, in_word);
        let hide = !word.is_empty() && (secret || word.len() > LONGEST);
        clean.push_str(if hide { REDACTED } else { word });
        clean.push_str(gap);
        secret = (hide && matches!(gap, "." | "/")) || assigns(word, gap);
        rest = next;
    }
    clean
}

/// `text` up to its first character that is an `end`, and the rest.
fn split(text: &str, end: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(end).unwrap_or(text.len()))
}

/// The characters of tokens, but `.` and `/`, which also join names and paths.
const fn in_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '~' | '+' | '%')
}

/// Whether a secret comes after `word` and `gap`, as in `code=x`, `token: x`, `"token":"x"` and
/// `\"token\":\"x\"`. A code is also what errors and processes have, so only `=` counts there.
fn assigns(word: &str, gap: &str) -> bool {
    let token = word.as_bytes().last_chunk();
    match gap.trim_matches(['"', '\\', ' ']) {
        "=" if word.eq_ignore_ascii_case("code") => true,
        "=" | ":" => token.is_some_and(|end: &[u8; 5]| end.eq_ignore_ascii_case(b"token")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const INSTANCE: &str = "6f1c2b1e-8f43-4c1b-9d55-0a1b2c3d4e5f";

    #[test]
    fn a_log_has_no_secrets() {
        let mut log = Clean(Vec::new());
        log.write_all(b"code=one&state=s").unwrap();
        log.flush().unwrap();
        assert_eq!(log.0, b"code=[redacted]&state=s");
    }

    #[test]
    fn ordinary_lines_stay_whole() {
        let data =
            r"C:\Users\me\AppData\Local\dev.qordia.desktop.acme.https.desks.acme.example-3a443";
        for line in [
            format!(
                "2026-12-03T10:15:30.123456Z  INFO qordia_adapter_tauri::pages: app.launched app=\"blotter\" instance=\"{INSTANCE}\""
            ),
            format!("cannot open a window error=label `app:chart:{INSTANCE}` already exists"),
            "the launcher ended with exit code: 1".to_owned(),
            format!("method=GET path=assets/index-DkL3f9aB.js data={data} status=200"),
        ] {
            assert_eq!(redact(&line), line);
        }
    }

    #[test]
    fn secrets_go_by_name_or_length() {
        let long = "x".repeat(LONGEST + 1);
        let jwt = format!("eyJhbGciOiJSUzI1NiJ9.{long}.sig");
        for (line, expected) in [
            (
                format!("Bearer {jwt}"),
                "Bearer eyJhbGciOiJSUzI1NiJ9.[redacted].[redacted]",
            ),
            (format!("é{long}é"), "é[redacted]é"),
            (
                r#"{"refresh_token":"a.b/c","n":1}"#.to_owned(),
                r#"{"refresh_token":"[redacted].[redacted]/[redacted]","n":1}"#,
            ),
            ("Token: abc".to_owned(), "Token: [redacted]"),
            ("code=ab%2Fcd".to_owned(), "code=[redacted]"),
            (
                r#"{\"token\":\"abc\"}"#.to_owned(),
                r#"{\"token\":\"[redacted]\"}"#,
            ),
        ] {
            assert_eq!(redact(&line), expected);
        }
    }

    proptest! {
        #[test]
        fn no_token_survives(before in r"\PC{0,20}", token in "[A-Za-z0-9_~+-]{37,60}", after in r"\PC{0,20}") {
            let line = format!("{before}{token}{after}");
            prop_assert!(!redact(&line).contains(&token));
        }
    }
}
