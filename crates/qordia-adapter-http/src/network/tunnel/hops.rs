//! Windows' lists of proxies and of hosts that go direct, read for an https URL.

use qordia_core::Limit;

/// A proxy that the tunnel sends `CONNECT` to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hop {
    pub(super) host: String,
    pub(super) port: u16,
}

/// The port of a proxy that names none, as WinHTTP takes it.
const PROXY_PORT: u16 = 80;

/// The proxies to try in turn for https, from `list` as WinHTTP writes it: `a:1;b:2`, or per
/// scheme, `http=a:1;https=b:2`, each perhaps after `http://`, or `None` if it names none for
/// https. Proxies the tunnel cannot use, as SOCKS or one reached over TLS, are left out, so that
/// a list of only those gives none to try. So are any past [`Limit::ProxiesPerAnswer`].
pub(super) fn proxies(list: &str) -> Option<Vec<Hop>> {
    let entries = list.split(separator).filter(|entry| !entry.is_empty());
    let mut for_https = entries
        .filter_map(|entry| match entry.split_once('=') {
            Some((scheme, proxy)) => scheme.eq_ignore_ascii_case("https").then_some(proxy),
            None => Some(entry),
        })
        .peekable();
    for_https.peek()?;
    let hops = for_https.filter_map(|entry| {
        let hop = hop(entry);
        if hop.is_none() {
            tracing::warn!(entry, "a proxy the desk cannot use is left out");
        }
        hop
    });
    Some(hops.take(Limit::ProxiesPerAnswer.max()).collect())
}

/// The proxy `entry` names, `host`, `host:port` or `[address]:port`, perhaps after `http://`.
pub(super) fn hop(entry: &str) -> Option<Hop> {
    let entry = match entry.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return None,
        None => entry,
    };
    let entry = entry.trim_end_matches('/');
    let (host, port) = match entry.strip_prefix('[') {
        Some(bracketed) => {
            let (host, rest) = bracketed.split_once(']')?;
            (host, rest.strip_prefix(':'))
        }
        None if entry.matches(':').count() > 1 => return None,
        None => match entry.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (entry, None),
        },
    };
    let port = port.map_or(Some(PROXY_PORT), |port| port.parse().ok())?;
    let host = host.to_owned();
    (!host.is_empty() && port != 0).then_some(Hop { host, port })
}

/// Whether `host` goes direct by `list`, Windows' bypass list: names and addresses that may hold
/// `*`, perhaps after a scheme or before a port, which are not weighed, and `<local>` for names
/// without a dot.
pub(super) fn bypassed(list: &str, host: &str) -> bool {
    let entries = list.split(separator).filter(|entry| !entry.is_empty());
    entries.take(Limit::ProxyBypassEntries.max()).any(|entry| {
        if entry.eq_ignore_ascii_case("<local>") {
            return !host.contains(['.', ':']);
        }
        let entry = entry.split_once("://").map_or(entry, |(_, rest)| rest);
        let entry = match entry.rsplit_once(':') {
            Some((name, port))
                if !name.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) =>
            {
                name
            }
            _ => entry,
        };
        glob(entry.as_bytes(), host.as_bytes())
    })
}

const fn separator(c: char) -> bool {
    matches!(c, ';' | ',' | ' ' | '\t' | '\r' | '\n')
}

/// Whether `text` matches `pattern`, where `*` stands for any run of bytes, ignoring ASCII case.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    // Each step moves on in the text, or in the pattern, or tries one more byte for a `*`.
    let most = (pattern.len() + 1).saturating_mul(text.len() + 1);
    for _ in 0..most {
        let Some(&byte) = text.get(t) else {
            break;
        };
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if c.eq_ignore_ascii_case(&byte) => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((at, from)) = star else {
                    return false;
                };
                star = Some((at, from + 1));
                (p, t) = (at + 1, from + 1);
            }
        }
    }
    t == text.len()
        && pattern
            .get(p..)
            .is_some_and(|rest| rest.iter().all(|&c| c == b'*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(host: &str, port: u16) -> Hop {
        Hop {
            host: host.to_owned(),
            port,
        }
    }

    #[test]
    fn a_list_of_proxies_is_tried_in_turn() {
        assert_eq!(
            proxies("a.test:1;b.test:2"),
            Some(vec![at("a.test", 1), at("b.test", 2)])
        );
        assert_eq!(
            proxies(" a.test:1  b.test "),
            Some(vec![at("a.test", 1), at("b.test", 80)])
        );
        assert_eq!(
            proxies("http://a.test:8080/"),
            Some(vec![at("a.test", 8080)])
        );
        assert_eq!(proxies("[::1]:3128"), Some(vec![at("::1", 3128)]));
        assert_eq!(proxies(""), None);
    }

    #[test]
    fn only_the_proxies_for_https_count() {
        let list = "http=web.test:80;https=secure.test:443;ftp=files.test:21";
        assert_eq!(proxies(list), Some(vec![at("secure.test", 443)]));
        assert_eq!(
            proxies("HTTPS=secure.test:1;all.test:2"),
            Some(vec![at("secure.test", 1), at("all.test", 2)])
        );
        assert_eq!(
            proxies("http=web.test:80"),
            None,
            "no proxy for https: direct"
        );
    }

    #[test]
    fn proxies_the_tunnel_cannot_use_are_left_out() {
        let list = "https://tls.test:443;socks=s.test:1080;socks5://s.test:1;a.test:1";
        assert_eq!(proxies(list), Some(vec![at("a.test", 1)]));
        let unusable = proxies("https://tls.test:443;socks5://s.test:1");
        assert_eq!(
            unusable,
            Some(Vec::new()),
            "only unusable proxies: no way at all"
        );
        for entry in [
            "a.test:port",
            "a.test:0",
            "a.test:70000",
            ":8080",
            "::1:8080",
            "[::1",
        ] {
            assert_eq!(hop(entry), None, "{entry}");
        }
    }

    #[test]
    fn an_answer_names_so_many_proxies_at_most() {
        let most = Limit::ProxiesPerAnswer.max();
        let list = |n: usize| {
            (0..n)
                .map(|i| format!("p{i}.test:1"))
                .collect::<Vec<_>>()
                .join(";")
        };
        assert_eq!(proxies(&list(most)).map(|hops| hops.len()), Some(most));
        assert_eq!(proxies(&list(most + 1)).map(|hops| hops.len()), Some(most));
    }

    #[test]
    fn hosts_on_the_bypass_list_go_direct() {
        let list = "<local>;*.corp.test;10.*;exact.test:8443;https://tls.test";
        for host in [
            "intranet",
            "a.corp.test",
            "A.CORP.TEST",
            "10.1.2.3",
            "exact.test",
            "tls.test",
        ] {
            assert!(bypassed(list, host), "{host}");
        }
        for host in [
            "corp.test",
            "a.corp.test.evil",
            "110.1.2.3",
            "example.test",
            "::1",
        ] {
            assert!(!bypassed(list, host), "{host}");
        }
        assert!(!bypassed("", "intranet"));
    }

    #[test]
    fn stars_match_any_run() {
        assert!(glob(b"*", b""));
        assert!(glob(b"a*b*c", b"aXXbYYc"));
        assert!(glob(b"*.test", b"a.b.test"));
        assert!(!glob(b"a*b", b"aXXc"));
        assert!(!glob(b"", b"a"));
        assert!(glob(b"**a**", b"bab"));
    }
}
