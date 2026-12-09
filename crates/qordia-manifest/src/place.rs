//! The one rule for whether a URL is inside a place: a folder, or one URL. The manifest keeps its
//! files inside its own folder by it, and policy allows desks, modules and state services by it.

use url::{Position, Url};

/// Whether `url` is `place` or inside it: the same scheme, user, host and port, and either the
/// same path with no query, or, when `place` ends in `/`, a path in its folder or below it.
///
/// Case matters, as some file systems tell it apart, except in a Windows drive letter. A path
/// with an encoded or back slash below the folder is never inside it, as a file system or a server
/// may read it as a step up. The folder's own path may have one, as some servers name folders so,
/// such as GitLab's `acme%2Fdesks`: whoever chose the place chose that.
#[must_use]
pub fn inside(place: &Url, url: &Url) -> bool {
    if place[..Position::BeforePath] != url[..Position::BeforePath] {
        return false;
    }
    let file = url.scheme() == "file";
    let ((want_drive, want), (have_drive, have)) =
        (drive(place.path(), file), drive(url.path(), file));
    if want_drive != have_drive {
        return false;
    }
    if want.ends_with('/') {
        have.strip_prefix(want)
            .is_some_and(|below| !hides_separator(below))
    } else {
        have == want && url.query().is_none()
    }
}

/// Whether `path` has an encoded or back slash, which a file system or a server may read as a step
/// up a folder.
#[must_use]
pub fn hides_separator(path: &str) -> bool {
    let encoded = |w: &[u8]| matches!(w, [b'%', b'2', b'f' | b'F'] | [b'%', b'5', b'c' | b'C']);
    path.contains('\\') || path.as_bytes().windows(3).any(encoded)
}

/// A `file:` path's drive letter on Windows, in upper case, and the rest of the path. Elsewhere,
/// `/c:` is a folder like any other.
fn drive(path: &str, file: bool) -> (Option<u8>, &str) {
    match path.as_bytes() {
        [b'/', letter, b':', ..] if file && cfg!(windows) && letter.is_ascii_alphabetic() => (
            Some(letter.to_ascii_uppercase()),
            path.get(3..).unwrap_or_default(),
        ),
        _ => (None, path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(place: &str, url: &str) -> bool {
        inside(&Url::parse(place).unwrap(), &Url::parse(url).unwrap())
    }

    #[test]
    fn a_folder_holds_what_is_inside_it_and_nothing_beside_it() {
        let folder = "https://desks.acme.example/trading/";
        for held in [
            "https://desks.acme.example/trading/qordia.json",
            "https://desks.acme.example/trading/fx/qordia.json?v=2",
            "https://desks.acme.example:443/trading/qordia.json",
        ] {
            assert!(allows(folder, held), "{held}");
        }
        for other in [
            "https://desks.acme.example/trading-evil/qordia.json",
            "https://desks.acme.example/qordia.json",
            "https://desks.acme.example.evil.example/trading/qordia.json",
            "https://user@desks.acme.example/trading/qordia.json",
            "https://desks.acme.example:8443/trading/qordia.json",
            "http://desks.acme.example/trading/qordia.json",
        ] {
            assert!(!allows(folder, other), "{other}");
        }
        assert!(allows("https://a.example", "https://a.example/a/b"));
    }

    #[test]
    fn any_other_url_holds_only_itself() {
        let file = "https://desks.acme.example/qordia.json";
        assert!(allows(file, file));
        assert!(allows(file, "https://desks.acme.example/qordia.json#top"));
        assert!(!allows(file, "https://desks.acme.example/qordia.json?v=2"));
        assert!(!allows(file, "https://desks.acme.example/qordia.json/x"));
    }

    #[test]
    fn a_hidden_step_up_is_never_inside() {
        let folder = "file:///C:/Program%20Files/Acme/Desks/";
        for sneaky in [
            "file:///C:/Program%20Files/Acme/Desks/..%5C..%5Cevil/qordia.json",
            "file:///C:/Program%20Files/Acme/Desks/..%2f..%2Fevil/qordia.json",
            // The URL parser takes these steps itself.
            r"file:///C:/Program%20Files/Acme/Desks/..\..\evil/qordia.json",
            "file:///C:/Program%20Files/Acme/Desks/%2e%2e/evil/qordia.json",
        ] {
            assert!(!allows(folder, sneaky), "{sneaky}");
        }
        assert!(allows(
            folder,
            "file:///C:/Program%20Files/Acme/Desks/fx/qordia.json"
        ));
        let named = "https://git.example/api/v4/projects/acme%2Fdesks/raw/";
        assert!(allows(named, &format!("{named}blotter/index.html")));
        assert!(!allows(named, &format!("{named}..%2F..%2Fevil/index.html")));
    }

    #[test]
    fn only_a_drive_letter_matches_in_either_case() {
        let windows = cfg!(windows);
        assert_eq!(
            allows("file:///C:/Desks/", "file:///c:/Desks/fx.json"),
            windows
        );
        assert!(!allows("file:///C:/Desks/", "file:///C:/desks/fx.json"));
        assert!(!allows("file:///C:/Desks/", "file:///D:/Desks/fx.json"));
        assert!(!allows("https://a.example/C:/", "https://a.example/c:/x"));
    }
}
