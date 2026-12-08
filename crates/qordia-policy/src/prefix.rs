//! URLs that policy allows. One ending in `/` allows its folder and everything inside it; any
//! other allows only itself.

use qordia_manifest::{inside, is_loadable};
use url::Url;

/// A URL that policy allows: https, http on a loopback host, or file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prefix(Url);

impl Prefix {
    /// An entry of policy, such as `https://desks.acme.example/`.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|error| format!("`{raw}` is not a URL ({error})"))?;
        if !is_loadable(&url) {
            return Err(format!("`{raw}` is not https, http on localhost, or file"));
        }
        // An entry that does not allow itself has an encoded or back slash in its path.
        if url.query().is_some() || url.fragment().is_some() || !inside(&url, &url) {
            return Err(format!(
                "`{raw}` has a query, a fragment, or an encoded / or \\ in its path"
            ));
        }
        Ok(Self(url))
    }

    /// Whether it allows `url`.
    pub(crate) fn matches(&self, url: &Url) -> bool {
        inside(&self.0, url)
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_loopback_http_and_files_are_entries() {
        for good in [
            "https://a.example/",
            "http://localhost:5173/",
            "file:///C:/Desks/",
        ] {
            assert_eq!(Prefix::parse(good).unwrap().as_str(), good);
        }
        for bad in [
            "http://a.example/",
            "ftp://a.example/",
            "desks/",
            "https://a.example/?x=1",
            "https://a.example/#x",
            "https://a.example/a%2Fb/",
        ] {
            assert!(Prefix::parse(bad).is_err(), "{bad}");
        }
    }
}
