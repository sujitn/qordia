//! The ways Windows names to servers, kept a while, as naming them may mean finding a PAC file
//! and running it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use qordia_core::{Limit, lock};
use qordia_sys_windows::{ProxySettings, SysError};
use tokio::sync::Semaphore;

use super::{Upstream, authority};
use crate::network::tunnel::hops::{bypassed, proxies};

/// How long a connection waits for Windows to name a server's proxies, WPAD and the PAC file
/// included. Then it takes the fixed proxies, and what Windows names later is kept for the next.
const LOOKUP: Duration = Duration::from_secs(5);

/// How long Windows may take to fetch the PAC file: longer than a connection waits, so that a
/// slow one still comes, for the next.
const FETCHING: Duration = Duration::from_secs(30);

/// How long the desk keeps what Windows named for a server, and that WPAD found no PAC file.
const KEPT: Duration = Duration::from_mins(5);

/// How long the desk takes the fixed proxies after the PAC file failed otherwise, before it asks
/// again.
const RETRY: Duration = Duration::from_secs(30);

/// `ERROR_WINHTTP_AUTODETECTION_FAILED`: WPAD found no PAC file on this network.
const NO_PAC_FILE: u32 = 12180;

/// What Windows named lately.
pub(in crate::network::tunnel) struct Lookup(Arc<Shared>);

struct Shared {
    kept: Mutex<Kept>,
    /// Held while Windows is asked, so that it is asked once at a time.
    asking: tokio::sync::Mutex<()>,
    /// One for each connection waiting on Windows.
    waiting: Arc<Semaphore>,
}

#[derive(Default)]
struct Kept {
    ways: HashMap<String, (Instant, Vec<Upstream>)>,
    /// Until when the desk takes the fixed proxies, as no PAC file answered.
    no_pac: Option<Instant>,
}

impl Default for Lookup {
    fn default() -> Self {
        Self(Arc::new(Shared {
            kept: Mutex::default(),
            asking: tokio::sync::Mutex::new(()),
            waiting: Arc::new(Semaphore::new(Limit::ProxyLookups.max())),
        }))
    }
}

impl Lookup {
    /// The ways Windows names to `host` at `port`: a PAC file's answer, perhaps found by WPAD,
    /// and failing a PAC file, the fixed proxies, unless `host` is on the bypass list. When
    /// Windows takes too long, or [`Limit::ProxyLookups`] connections wait on it already, the
    /// fixed proxies, for this connection only.
    pub(super) async fn to(&self, host: &str, port: u16) -> Vec<Upstream> {
        let host = host.to_ascii_lowercase();
        let key = authority(&host, port);
        if let Some(ways) = self.0.get(&key) {
            return ways;
        }
        let Some(settings) = settings().await else {
            return vec![Upstream::Direct];
        };
        let fixed = fixed(&settings, &host);
        if !(settings.auto_detect || settings.pac.is_some()) {
            self.0.put(key, fixed.clone());
            return fixed;
        }
        if self.0.no_pac() {
            return fixed;
        }
        let Ok(waiting) = Arc::clone(&self.0.waiting).try_acquire_owned() else {
            tracing::warn!("too many connections wait on Windows: the fixed proxies, for now");
            return fixed;
        };
        let shared = Arc::clone(&self.0);
        let unasked = fixed.clone();
        // On a task of its own, so that what Windows names is kept even after the wait.
        let asked = tokio::spawn(async move {
            let ways = shared.ask(key, settings, unasked).await;
            drop(waiting);
            ways
        });
        if let Ok(Ok(ways)) = tokio::time::timeout(LOOKUP, asked).await {
            return ways;
        }
        tracing::warn!("Windows named no proxies in time: the fixed proxies, for now");
        fixed
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        lock(&self.0.kept).ways.is_empty()
    }
}

impl Shared {
    /// Asks Windows, once at a time, for the ways to the server `key` that `settings` give, and
    /// keeps them. When no PAC file answers, the `fixed` proxies, and the desk asks no more for a
    /// while.
    async fn ask(
        &self,
        key: String,
        settings: ProxySettings,
        fixed: Vec<Upstream>,
    ) -> Vec<Upstream> {
        let _asking = self.asking.lock().await;
        if let Some(ways) = self.get(&key) {
            return ways;
        }
        if self.no_pac() {
            return fixed;
        }
        let url = pac_url(&key);
        let answer = tokio::task::spawn_blocking(move || {
            qordia_sys_windows::pac_answer(&url, &settings, FETCHING)
        });
        let ways = match answer.await {
            Ok(Ok(Some(list))) => listed(&list),
            Ok(Ok(None)) => vec![Upstream::Direct],
            Ok(Err(error)) => {
                tracing::debug!(%error, "no PAC file answers, so the fixed proxies are used");
                lock(&self.kept).no_pac = Some(Instant::now() + unanswered(error));
                return fixed;
            }
            Err(error) => {
                tracing::warn!(%error, "cannot ask Windows for proxies: the fixed ones, for now");
                return fixed;
            }
        };
        self.put(key, ways.clone());
        ways
    }

    fn get(&self, key: &str) -> Option<Vec<Upstream>> {
        let kept = lock(&self.kept);
        let (at, ways) = kept.ways.get(key)?;
        (at.elapsed() < KEPT).then(|| ways.clone())
    }

    fn no_pac(&self) -> bool {
        lock(&self.kept)
            .no_pac
            .is_some_and(|until| Instant::now() < until)
    }

    /// Keeps `ways` for `key`. When [`Limit::CachedRoutes`] are kept, the old ones make room, and
    /// failing that, all.
    fn put(&self, key: String, ways: Vec<Upstream>) {
        let mut kept = lock(&self.kept);
        let most = Limit::CachedRoutes.max();
        if kept.ways.len() >= most {
            kept.ways.retain(|_, (at, _)| at.elapsed() < KEPT);
        }
        if kept.ways.len() >= most {
            kept.ways.clear();
        }
        kept.ways.insert(key, (Instant::now(), ways));
    }
}

/// The user's proxy settings, read off the async threads.
async fn settings() -> Option<ProxySettings> {
    let read = tokio::task::spawn_blocking(qordia_sys_windows::proxy_settings).await;
    let read = read
        .map_err(|error| error.to_string())
        .and_then(|read| read.map_err(|error| error.to_string()));
    let unread = |error: &String| {
        tracing::warn!(%error, "cannot read the proxy settings, so the desk goes direct");
    };
    read.inspect_err(unread).ok()
}

/// How long the desk takes the fixed proxies for every server, as the PAC file failed with
/// `error`: a while when WPAD found none, and briefly else, as when a PAC file comes slowly.
fn unanswered(error: SysError) -> Duration {
    if error.code == NO_PAC_FILE {
        KEPT
    } else {
        RETRY
    }
}

/// The fixed proxies in `settings` to `host`, unless it is on their bypass list.
fn fixed(settings: &ProxySettings, host: &str) -> Vec<Upstream> {
    let bypass = settings.bypass.as_deref().unwrap_or_default();
    match &settings.proxies {
        Some(list) if !bypassed(bypass, host) => listed(list),
        _ => vec![Upstream::Direct],
    }
}

/// The ways named by `list`, proxies as Windows writes them: direct if it names none for https,
/// and none at all if it names only proxies the tunnel cannot use.
fn listed(list: &str) -> Vec<Upstream> {
    match proxies(list) {
        Some(hops) => hops
            .into_iter()
            .map(|hop| Upstream::Proxy { hop, basic: None })
            .collect(),
        None => vec![Upstream::Direct],
    }
}

/// The URL a PAC file is asked about for the server `key`, `host:port`: with no port when it is
/// https's own, as browsers give it.
fn pac_url(key: &str) -> String {
    format!("https://{}/", key.strip_suffix(":443").unwrap_or(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct() -> Vec<Upstream> {
        vec![Upstream::Direct]
    }

    #[test]
    fn so_many_servers_are_kept_and_no_more() {
        let lookup = Lookup::default();
        let most = Limit::CachedRoutes.max();
        for n in 0..most {
            lookup.0.put(format!("s{n}.test:443"), direct());
        }
        assert_eq!(lock(&lookup.0.kept).ways.len(), most);
        assert!(lookup.0.get("s0.test:443").is_some());
        lookup.0.put("one.more.test:443".to_owned(), direct());
        assert_eq!(lock(&lookup.0.kept).ways.len(), 1);
        assert_eq!(lookup.0.get("one.more.test:443"), Some(direct()));
    }

    #[tokio::test]
    async fn when_no_pac_file_answers_the_fixed_proxies_go_for_every_server_a_while() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = ProxySettings {
            pac: Some(format!("http://{}/proxy.pac", closed.local_addr().unwrap())),
            ..ProxySettings::default()
        };
        drop(closed);
        let lookup = Lookup::default();
        let fixed = listed("proxy.test:8080");
        let ways = lookup
            .0
            .ask("a.test:443".to_owned(), settings, fixed.clone());
        assert_eq!(ways.await, fixed);
        assert!(lookup.0.no_pac());
        assert_eq!(
            lookup.0.get("a.test:443"),
            None,
            "nor is it kept for the server"
        );
    }

    #[test]
    fn only_a_network_without_wpad_puts_the_pac_file_off_for_long() {
        let failed = |code| SysError {
            call: "WinHttpGetProxyForUrl",
            code,
        };
        assert_eq!(unanswered(failed(NO_PAC_FILE)), KEPT);
        // ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT and ERROR_WINHTTP_TIMEOUT.
        assert_eq!(unanswered(failed(12167)), RETRY);
        assert_eq!(unanswered(failed(12002)), RETRY);
    }

    #[test]
    fn a_list_naming_no_proxy_for_https_goes_direct() {
        assert_eq!(listed("http=web.test:80"), direct());
        assert_eq!(listed("a.test:1").len(), 1);
        assert_eq!(listed("https://tls.test:443"), []);
    }

    #[test]
    fn a_pac_file_is_asked_about_a_url_as_browsers_write_it() {
        assert_eq!(pac_url("a.test:443"), "https://a.test/");
        assert_eq!(pac_url("a.test:8443"), "https://a.test:8443/");
        assert_eq!(pac_url("[::1]:443"), "https://[::1]/");
    }

    #[test]
    fn the_fixed_proxies_skip_the_bypass_list() {
        let settings = ProxySettings {
            proxies: Some("proxy.test:8080".to_owned()),
            bypass: Some("*.corp.test;<local>".to_owned()),
            ..ProxySettings::default()
        };
        assert_eq!(fixed(&settings, "a.corp.test"), direct());
        assert_eq!(fixed(&settings, "intranet"), direct());
        assert!(matches!(
            &fixed(&settings, "a.test")[..],
            [Upstream::Proxy { .. }]
        ));
        assert_eq!(fixed(&ProxySettings::default(), "a.test"), direct());
    }
}
