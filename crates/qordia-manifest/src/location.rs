//! Where things in a manifest load from. Relative references resolve against the manifest's
//! own location. Only https, or plain http on a loopback host, may be loaded from the
//! network; files may be loaded only from a local manifest's own folder.

use url::Url;

use crate::error::Issue;
use crate::model::AppSource;
use crate::place::inside;

/// The only hosts allowed over plain http: local dev servers. Matched exactly.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// Where a manifest, platform or module, was loaded from, and the folder relative references in it
/// resolve in.
#[derive(Debug)]
pub struct Base {
    url: Url,
    folder: Url,
}

impl Base {
    /// A base for a manifest loaded from `url`: a `file:` URL or an allowed network URL.
    ///
    /// # Errors
    ///
    /// An [`Issue`] for any other URL.
    pub fn new(url: &Url) -> Result<Self, Issue> {
        let refused = || {
            Issue::new(
                ".",
                format!("the manifest's location `{url}` is not a file or an allowed URL"),
                "load the manifest from a file, an https URL, or http on localhost",
            )
        };
        if !is_loadable(url) {
            return Err(refused());
        }
        let folder = url.join("./").map_err(|_| refused())?;
        Ok(Self {
            url: url.clone(),
            folder,
        })
    }

    /// Resolves `raw`, found at `path`, and checks that it may be loaded: a network URL that
    /// [`check_network`] allows, or a file in the manifest's folder.
    ///
    /// # Errors
    ///
    /// An [`Issue`] at `path` when it may not.
    pub fn resolve(&self, raw: &str, path: &str) -> Result<Url, Issue> {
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

    /// Resolves `raw`, found at `path`, as a file in the manifest's folder or below it, local or
    /// on the network: not a folder, not the manifest itself, and with no query or fragment.
    ///
    /// # Errors
    ///
    /// An [`Issue`] at `path` when it is not such a file.
    pub fn file(&self, raw: &str, path: &str) -> Result<Url, Issue> {
        let url = self.resolve(raw, path)?;
        let plain = url.query().is_none() && url.fragment().is_none();
        if plain && self.contains(&url) && !url.path().ends_with('/') && url != self.url {
            return Ok(url);
        }
        Err(Issue::new(
            path,
            format!("`{raw}` is not a file in the manifest's folder"),
            "use the path of a file in the manifest's folder, such as `dist/index.js`",
        ))
    }

    /// Where the manifest was loaded from.
    pub(crate) const fn url(&self) -> &Url {
        &self.url
    }

    /// The manifest's folder, ending in `/`.
    #[must_use]
    pub const fn folder(&self) -> &Url {
        &self.folder
    }

    /// Whether `url` is in the manifest's folder.
    fn contains(&self, url: &Url) -> bool {
        inside(&self.folder, url)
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
        "http" => is_loopback(url),
        _ => false,
    };
    if allowed {
        return Ok(());
    }
    Err(NetworkRefusal {
        url: url.to_string(),
    })
}

/// Whether a manifest may load from `url`: a file, or a URL [`check_network`] allows.
#[must_use]
pub fn is_loadable(url: &Url) -> bool {
    url.scheme() == "file" || check_network(url).is_ok()
}

/// Whether `url` is on a loopback host, such as a local dev server.
pub(crate) fn is_loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| LOOPBACK.contains(&host))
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

/// Bases for the crate's unit tests.
#[cfg(test)]
pub(crate) mod testing {
    use super::Base;
    use url::Url;

    pub(crate) fn base(url: &str) -> Base {
        Base::new(&Url::parse(url).unwrap()).unwrap()
    }

    /// The base of a desk at `C:/desk/qordia.json`.
    pub(crate) fn local() -> Base {
        base("file:///C:/desk/qordia.json")
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{base, local};
    use super::*;
    use proptest::prelude::*;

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
    fn files_are_in_the_folder_and_not_the_manifest() {
        let module = base("https://modules.acme.example/audit/qordia-module.json");
        let file = module.file("dist/index.js", "main").unwrap();
        assert_eq!(
            file.as_str(),
            "https://modules.acme.example/audit/dist/index.js"
        );
        for raw in [
            "",
            "qordia-module.json",
            "dist/",
            "#x",
            "?v=1",
            "index.js?v=1",
            "https://cdn.acme.example/x.js",
        ] {
            let issue = module.file(raw, "main").unwrap_err();
            assert_eq!(
                issue.problem,
                format!("`{raw}` is not a file in the manifest's folder")
            );
        }
        let outside = local().file("../x.js", "main").unwrap_err();
        assert!(
            outside
                .problem
                .ends_with("is outside the manifest's folder"),
            "{outside}"
        );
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
