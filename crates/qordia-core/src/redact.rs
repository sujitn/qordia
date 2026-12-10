//! Keeps secrets out of logs.

use std::io::{self, Write};

/// What a secret is replaced by.
pub const REDACTED: &str = "[redacted]";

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

/// `text` without the words that look like tokens, being longer than a UUID, without the values
/// of `code=` and of anything whose name ends in `token`, and without the user, the query's values
/// and the fragment of a URL.
///
/// ```
/// use qordia_core::redact;
///
/// assert_eq!(redact("GET /callback?code=Splx&x=1"), "GET /callback?code=[redacted]&x=1");
/// assert_eq!(
///     redact("GET https://me:pw@acme.example/a?sig=Splx#top"),
///     "GET https://[redacted]@acme.example/a?sig=[redacted]#[redacted]",
/// );
/// ```
#[must_use]
pub fn redact(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    // Whether the next word is a secret, whatever it looks like.
    let mut secret = false;
    let mut url = InUrl::No;
    // Each turn takes a word or a gap off `rest`.
    while !rest.is_empty() {
        let (word, after) = split(rest, |c| !in_word(c));
        let (gap, next) = split(after, in_word);
        let hide = !word.is_empty() && (secret || url.hides() || word.len() > LONGEST);
        clean.push_str(if hide { REDACTED } else { word });
        secret = (hide && matches!(gap, "." | "/")) || assigns(word, gap);
        rest = next;
        let user = after.strip_prefix("://").and_then(user);
        match (url, user) {
            // A URL inside another's path has a user to hide too.
            (_, Some(user)) if !url.hides() => {
                clean.push_str("://");
                clean.push_str(REDACTED);
                rest = after.get(3 + user.len()..).unwrap_or_default();
                url = InUrl::Path;
            }
            (InUrl::No, None) if !word.is_empty() && gap.starts_with("://") => {
                clean.push_str(gap);
                url = InUrl::Path.after(gap);
            }
            _ => {
                clean.push_str(gap);
                url = url.after(gap);
            }
        }
    }
    clean
}

/// The user and password at the start of a URL's authority, `authority` and what follows it, up
/// to the `@` they end with.
fn user(authority: &str) -> Option<&str> {
    let end = authority
        .find(|c| matches!(c, '/' | '?' | '#') || ends_url(c))
        .unwrap_or(authority.len());
    let at = authority.get(..end)?.rfind('@')?;
    authority.get(..at)
}

/// Where the scan is in a URL. A query's values and a fragment are secrets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InUrl {
    No,
    Path,
    Name,
    Value,
    Fragment,
}

impl InUrl {
    const fn hides(self) -> bool {
        matches!(self, Self::Value | Self::Fragment)
    }

    /// Where the scan is after `gap`, in a URL.
    fn after(self, gap: &str) -> Self {
        let mut place = self;
        for c in gap.chars() {
            place = match (place, c) {
                (Self::No, _) => return Self::No,
                (_, c) if ends_url(c) => return Self::No,
                (_, '#') | (Self::Fragment, _) => Self::Fragment,
                (Self::Path, '?') | (Self::Name | Self::Value, '&' | ';') => Self::Name,
                (Self::Name, '=') => Self::Value,
                (place, _) => place,
            };
        }
        place
    }
}

/// Whether `c` ends a URL in text: a space, a quote, an angle bracket or a backslash, as before a
/// quote in JSON.
fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\')
}

/// `text` up to its first character that is an `end`, and the rest.
fn split(text: &str, end: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(end).unwrap_or(text.len()))
}

/// The characters of tokens, but `.` and `/`, which also join names and paths.
const fn in_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '~' | '+' | '%')
}

/// Whether a value named `name` is a secret: one whose name ends in `token`, as `access_token`,
/// `idToken` and `token` do.
#[must_use]
pub fn names_secret(name: &str) -> bool {
    let end: Option<&[u8; 5]> = name.as_bytes().last_chunk();
    end.is_some_and(|end| end.eq_ignore_ascii_case(b"token"))
}

/// Whether a secret comes after `word` and `gap`, as in `code=x`, `token: x`, `"token":"x"` and
/// `\"token\":\"x\"`. A code is also what errors and processes have, so only `=` counts there.
fn assigns(word: &str, gap: &str) -> bool {
    match gap.trim_matches(['"', '\\', ' ']) {
        "=" if word.eq_ignore_ascii_case("code") => true,
        "=" | ":" => names_secret(word),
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

    #[test]
    fn a_url_keeps_its_place_and_not_its_secrets() {
        for (line, expected) in [
            (
                "refused https://me:pw@desks.acme.example:8443/x/qordia.json?sig=Ab1&v=2#frag: 403",
                "refused https://[redacted]@desks.acme.example:8443/x/qordia.json?sig=[redacted]&v=[redacted]#[redacted]: 403",
            ),
            (
                r#"{"url":"https://h.example/p?q=a.b","n":2}"#,
                r#"{"url":"https://h.example/p?q=[redacted].[redacted]","n":2}"#,
            ),
            (
                "qordia://launch?manifest=https://desks.acme.example/x/ opened",
                "qordia://launch?manifest=[redacted]://[redacted].[redacted].[redacted]/[redacted]/ opened",
            ),
            (
                "cannot reach https://desks.acme.example/x/: 404 at ?a=b",
                "cannot reach https://desks.acme.example/x/: 404 at ?a=b",
            ),
            (
                "see file:///C:/Desks/a?b=c",
                "see file:///C:/Desks/a?b=[redacted]",
            ),
            (
                "GET https://proxy.example/get/https://me:pw@target.example/x",
                "GET https://proxy.example/get/https://[redacted]@target.example/x",
            ),
        ] {
            assert_eq!(redact(line), expected);
        }
    }

    proptest! {
        #[test]
        fn no_secret_of_a_url_survives(
            host in "[a-z]{1,10}(\\.[a-z]{1,10}){0,2}",
            name in "[a-z]{1,8}",
            user in "QU[A-Z0-9]{1,10}",
            value in "QV[A-Z0-9._~-]{1,20}",
            end in "( .*)?",
        ) {
            let line = format!("at https://{user}:{value}@{host}/p?{name}={value}#{value}{end}");
            let clean = redact(&line);
            prop_assert!(!clean.contains(&user) && !clean.contains(&value), "{clean}");
            prop_assert!(clean.contains(&host), "{clean}");
        }

        #[test]
        fn no_token_survives(before in r"\PC{0,20}", token in "[A-Za-z0-9_~+-]{37,60}", after in r"\PC{0,20}") {
            let line = format!("{before}{token}{after}");
            prop_assert!(!redact(&line).contains(&token));
        }
    }
}
