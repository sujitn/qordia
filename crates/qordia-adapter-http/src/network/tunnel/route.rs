//! Which way a connection goes, as the computer's settings say: through proxies tried in turn, or
//! direct.

use axum::http::Uri;
use hyper_util::client::proxy::matcher::Matcher;

use super::hops::{self, Hop};

mod windows;

/// One way to a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Upstream {
    Direct,
    /// Through `hop`, with `basic`, a whole `Proxy-Authorization`, from the proxy's URL.
    Proxy {
        hop: Hop,
        basic: Option<String>,
    },
}

/// Where the desk learns its way to servers.
pub(super) enum Routes {
    /// `HTTPS_PROXY` and `NO_PROXY`, as curl reads them.
    Rules(Box<Matcher>),
    /// The user's settings, as WinHTTP reads them: a PAC file, perhaps found by WPAD, or fixed
    /// proxies. Before them, `NO_PROXY`, when set, sends the servers it lists direct.
    Windows {
        lookup: windows::Lookup,
        unproxied: Option<Box<Matcher>>,
    },
}

/// The variables that set proxies for https, as curl reads them.
const VARIABLES: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"];

impl Routes {
    /// The computer's ways: the variables when they set proxies, as for developers and CI, and
    /// else the user's settings.
    pub(super) fn of_computer() -> Self {
        /// Stands for whatever proxy Windows names: only which servers `NO_PROXY` lists matters.
        const ANY_PROXY: &str = "http://proxy.invalid";
        let set = VARIABLES
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
        if set {
            return Self::Rules(Box::new(Matcher::from_env()));
        }
        let listed = ["NO_PROXY", "no_proxy"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|list| !list.is_empty()));
        let unproxied =
            listed.map(|list| Box::new(Matcher::builder().https(ANY_PROXY).no(list).build()));
        Self::Windows {
            lookup: windows::Lookup::default(),
            unproxied,
        }
    }

    /// The ways to try in turn to `host` at `port`, for https.
    pub(super) async fn to(&self, host: &str, port: u16) -> Vec<Upstream> {
        let Ok(uri) = format!("https://{}/", authority(host, port)).parse::<Uri>() else {
            return vec![Upstream::Direct];
        };
        match self {
            Self::Rules(matcher) => ruled(matcher, &uri),
            Self::Windows { lookup, unproxied } => {
                let listed = unproxied.as_deref();
                if listed.is_some_and(|rules| rules.intercept(&uri).is_none()) {
                    return vec![Upstream::Direct];
                }
                lookup.to(host, port).await
            }
        }
    }
}

/// The way `matcher` gives to `uri`. A proxy the tunnel cannot use, as one reached over TLS,
/// gives none, rather than direct, which the rules did not ask for.
fn ruled(matcher: &Matcher, uri: &Uri) -> Vec<Upstream> {
    let Some(intercept) = matcher.intercept(uri) else {
        return vec![Upstream::Direct];
    };
    // Without the credentials, which the intercept holds apart.
    let proxy = intercept.uri().to_string();
    let Some(hop) = hops::hop(&proxy) else {
        tracing::warn!(
            proxy,
            "a proxy the desk cannot use: it takes http:// proxies"
        );
        return Vec::new();
    };
    let basic = intercept.basic_auth().and_then(|value| value.to_str().ok());
    let basic = basic.map(ToOwned::to_owned);
    vec![Upstream::Proxy { hop, basic }]
}

/// `host:port`, with an IPv6 address in brackets.
pub(super) fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use hyper_util::client::proxy::matcher::Matcher;

    use super::*;

    fn rules(https: &str, no: &str) -> Matcher {
        Matcher::builder().https(https).no(no).build()
    }

    /// The way `matcher` gives to `host` on https's port.
    fn to(matcher: &Matcher, host: &str) -> Vec<Upstream> {
        ruled(matcher, &format!("https://{host}/").parse().unwrap())
    }

    #[tokio::test]
    async fn no_proxy_sends_a_server_direct_before_windows_is_asked() {
        let routes = Routes::Windows {
            lookup: windows::Lookup::default(),
            unproxied: Some(Box::new(rules("http://proxy.invalid", "corp.test"))),
        };
        assert_eq!(routes.to("a.corp.test", 443).await, [Upstream::Direct]);
        let Routes::Windows { lookup, .. } = &routes else {
            unreachable!()
        };
        assert!(lookup.is_empty());
    }

    #[test]
    fn a_proxy_from_a_variable_takes_its_credentials_along() {
        let ways = to(&rules("http://u:p@proxy.test:3128", ""), "a.test");
        let Upstream::Proxy { hop, basic } = &ways[0] else {
            panic!("{ways:?}");
        };
        assert_eq!((hop.host.as_str(), hop.port), ("proxy.test", 3128));
        assert_eq!(basic.as_deref(), Some("Basic dTpw"));
        let ways = to(&rules("proxy.test", ""), "a.test");
        assert!(matches!(&ways[..], [Upstream::Proxy { basic: None, .. }]));
        let ways = to(&rules("http://u:p@[::1]:3128", ""), "a.test");
        let hop = Hop {
            host: "::1".to_owned(),
            port: 3128,
        };
        assert!(
            matches!(&ways[..], [Upstream::Proxy { hop: found, basic: Some(_) }] if *found == hop)
        );
    }

    #[test]
    fn no_proxy_goes_direct() {
        let matcher = rules("http://proxy.test:3128", "corp.test");
        assert_eq!(to(&matcher, "a.corp.test"), [Upstream::Direct]);
        assert_eq!(to(&rules("", ""), "a.test"), [Upstream::Direct]);
    }

    #[test]
    fn a_proxy_over_tls_gives_no_way() {
        let ways = to(&rules("https://proxy.test:443", ""), "a.test");
        assert_eq!(ways, []);
    }

    #[test]
    fn an_address_goes_in_brackets() {
        assert_eq!(authority("::1", 443), "[::1]:443");
        assert_eq!(authority("a.test", 443), "a.test:443");
    }
}
