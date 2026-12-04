//! Where things in a manifest load from. Relative references resolve against the manifest's
//! own location. Only https, or plain http on a loopback host, may be loaded from the
//! network; files may be loaded only from a local manifest's own folder.

use qordia_core::Limit;
use url::Url;

use crate::error::Issue;
use crate::model::AppSource;

/// The only hosts allowed over plain http: local dev servers. Matched exactly.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// The manifest's location and the folder relative references resolve in.
#[derive(Debug)]
pub(crate) struct Base {
    url: Url,
    folder: Url,
}

impl Base {
    /// A base for a manifest loaded from `url`: a `file:` URL or an allowed network URL.
    pub(crate) fn new(url: &Url) -> Result<Self, Issue> {
        let refused = || {
            Issue::new(
                ".",
                format!("the manifest's location `{url}` is not a file or an allowed URL"),
                "load the manifest from a file, an https URL, or http on localhost",
            )
        };
        if url.scheme() != "file" && check_network(url).is_err() {
            return Err(refused());
        }
        let folder = url.join("./").map_err(|_| refused())?;
        Ok(Self {
            url: url.clone(),
            folder,
        })
    }

    /// Resolves `raw`, found at `path`, and checks that it may be loaded.
    pub(crate) fn resolve(&self, raw: &str, path: &str) -> Result<Url, Issue> {
        let url = self.url.join(raw).map_err(|error| {
            Issue::new(
                path,
                format!("`{raw}` is not a valid URL or path: {error}"),
                "use an https URL, or a path relative to the manifest",
            )
        })?;
        match url.scheme() {
            "https" | "http" => check_network(&url).map(|()| url).map_err(|refusal| {
                let fix = "use https, or http://localhost for a local dev server";
                Issue::new(path, refusal.to_string(), fix)
            }),
            "file" if self.contains(&url) => Ok(url),
            "file" => Err(Issue::new(
                path,
                format!("`{raw}` is outside the manifest's folder"),
                "keep files in the manifest's folder or below it, and use a relative path",
            )),
            scheme => Err(Issue::new(
                path,
                format!("`{raw}` uses the `{scheme}` scheme"),
                "use an https URL, or a path relative to the manifest",
            )),
        }
    }

    /// Where the manifest was loaded from.
    pub(crate) const fn url(&self) -> &Url {
        &self.url
    }

    /// A stable name for the desk: its `platform.id`, plus the origin for a manifest from
    /// the network, so a manifest from another site cannot take over a desk's data.
    ///
    /// The origin is encoded injectively into identifier characters: lowercase letters,
    /// digits and `.` stay, and every other byte (`-` included) becomes `-` and two hex
    /// digits. So `desks-acme.example` and `desks.acme.example` stay apart.
    pub(crate) fn desk_id(&self, platform_id: &str) -> String {
        let url = &self.url;
        // A `file:` URL has no port, so a local desk is named by its `platform.id` alone.
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
            return platform_id.to_owned();
        };
        let origin = format!("{}.{host}:{port}", url.scheme());
        format!("{platform_id}.{}", escape(&origin))
    }

    /// A `file:` URL inside the manifest's folder. Dot segments are already resolved, and a
    /// remote folder is never a prefix of a `file:` URL.
    fn contains(&self, url: &Url) -> bool {
        url.as_str().starts_with(self.folder.as_str())
    }
}

/// Why a URL may not be loaded from the network.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("`{url}` is not https or http on localhost")]
pub struct NetworkRefusal {
    /// The refused URL.
    pub url: String,
}

/// The one rule for what may load from the network, for manifests, apps, links and
/// redirects alike: https, or plain http on a loopback host (`localhost`, `127.0.0.1` or
/// `[::1]`, matched exactly).
///
/// # Errors
///
/// [`NetworkRefusal`] for any other URL.
pub fn check_network(url: &Url) -> Result<(), NetworkRefusal> {
    let allowed = match url.scheme() {
        "https" => true,
        "http" => url.host_str().is_some_and(|host| LOOPBACK.contains(&host)),
        _ => false,
    };
    if allowed {
        return Ok(());
    }
    Err(NetworkRefusal {
        url: url.to_string(),
    })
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
        let hex = [byte >> 4, byte & 0xf].map(|nibble| char::from_digit(u32::from(nibble), 16));
        escaped.push('-');
        escaped.extend(hex.into_iter().flatten());
    }
    escaped
}

/// Splits a resolved app URL into where it loads from. A `file:` URL names the entry page
/// of a static bundle, whose folder is the bundle's root.
pub(crate) fn app_source(url: Url) -> AppSource {
    if url.scheme() != "file" {
        return AppSource::Remote(url);
    }
    let root = url.join("./").unwrap_or_else(|_| url.clone());
    let folder = root.path().strip_suffix('/').unwrap_or(root.path());
    let mut entry = url.path().strip_prefix(folder).unwrap_or("/").to_owned();
    for (mark, part) in [('?', url.query()), ('#', url.fragment())] {
        if let Some(part) = part {
            entry.push(mark);
            entry.push_str(part);
        }
    }
    debug_assert!(entry.starts_with('/'));
    AppSource::Bundle { root, entry }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn base(url: &str) -> Base {
        Base::new(&Url::parse(url).unwrap()).unwrap()
    }

    fn local() -> Base {
        base("file:///C:/desk/qordia.json")
    }

    fn bundle(raw: &str) -> (String, String) {
        match app_source(local().resolve(raw, "p").unwrap()) {
            AppSource::Bundle { root, entry } => (root.to_string(), entry),
            AppSource::Remote(url) => panic!("{url} is remote"),
        }
    }

    #[test]
    fn relative_paths_in_a_local_manifest_are_bundles() {
        let root = "file:///C:/desk/apps/blotter/".to_owned();
        assert_eq!(
            bundle("apps/blotter/index.html"),
            (root.clone(), "/index.html".to_owned())
        );
        assert_eq!(
            bundle("./apps/blotter/index.html?mode=dark#top"),
            (root.clone(), "/index.html?mode=dark#top".to_owned())
        );
        assert_eq!(bundle("apps/blotter/"), (root, "/".to_owned()));
        assert_eq!(bundle("index.html").0, "file:///C:/desk/");
    }

    #[test]
    fn files_outside_the_manifest_folder_are_refused() {
        for raw in [
            "../other/index.html",
            "apps/../../x.html",
            "%2e%2e/x.html",
            "/x.html",
            "file:///C:/elsewhere/x.html",
        ] {
            let issue = local().resolve(raw, "apps[0].details.url").unwrap_err();
            assert_eq!(issue.path, "apps[0].details.url");
            assert!(
                issue.problem.ends_with("is outside the manifest's folder"),
                "{raw}: {issue}"
            );
        }
        let remote = base("https://desks.acme.example/trading/qordia.json");
        assert!(remote.resolve("file:///C:/desk/x.html", "p").is_err());
    }

    #[test]
    fn the_network_needs_https_or_loopback_http() {
        for allowed in [
            "https://charts.acme.example/app",
            "http://localhost:5173/",
            "http://127.0.0.1:8080/x",
            "http://[::1]:3000/",
        ] {
            assert!(
                matches!(
                    app_source(local().resolve(allowed, "p").unwrap()),
                    AppSource::Remote(_)
                ),
                "{allowed}"
            );
        }
        for refused in [
            "http://example.com/app",
            "http://localhost.evil.example/",
            "http://127.0.0.2/",
        ] {
            let issue = local().resolve(refused, "p").unwrap_err();
            assert!(
                issue.problem.ends_with("is not https or http on localhost"),
                "{refused}: {issue}"
            );
        }
        assert!(
            local()
                .resolve("ftp://x/y", "p")
                .unwrap_err()
                .problem
                .contains("`ftp` scheme")
        );
        assert!(
            local()
                .resolve("http://", "p")
                .unwrap_err()
                .problem
                .contains("not a valid URL")
        );
    }

    #[test]
    fn relative_paths_in_a_remote_manifest_stay_remote() {
        let remote = base("https://desks.acme.example/trading/qordia.json");
        let url = remote.resolve("apps/chart/", "p").unwrap();
        assert_eq!(
            url.as_str(),
            "https://desks.acme.example/trading/apps/chart/"
        );
        assert!(matches!(app_source(url), AppSource::Remote(_)));
    }

    #[test]
    fn manifests_load_only_from_files_or_allowed_urls() {
        for refused in [
            "http://example.com/q.json",
            "data:text/plain,x",
            "ftp://x/q.json",
        ] {
            assert!(
                Base::new(&Url::parse(refused).unwrap()).is_err(),
                "{refused}"
            );
        }
    }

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

    proptest! {
        /// Whatever the relative path, a local file it resolves to is inside the folder.
        #[test]
        fn resolved_files_never_escape_the_folder(parts in proptest::collection::vec(prop_oneof![
            Just(".."), Just("."), Just("%2e%2e"), Just("%2E."), Just("a"), Just("b%2f.."), Just(""), Just(r"\.."), Just(r"a\..\.."),
        ], 1..8)) {
            let raw = parts.join("/");
            if let Ok(url) = local().resolve(&raw, "p") {
                prop_assert!(url.as_str().starts_with("file:///C:/desk/"), "{raw} -> {url}");
            }
        }
    }
}
