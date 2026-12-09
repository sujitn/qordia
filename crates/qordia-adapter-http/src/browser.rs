//! The user's own browser, and the loopback address it comes back to (RFC 8252).

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::sync::Mutex;
use std::sync::mpsc::SyncSender;

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, Uri, header};
use axum::response::{Html, IntoResponse};
use qordia_auth::{Browser, BrowserError, Report};
use qordia_core::lock;
use tokio::runtime::Handle;
use tokio::task::JoinSet;
use url::Url;

use crate::tell;

/// What the browser shows once the user has signed in.
const BACK: &str =
    "<!doctype html><title>Qordia</title><p>You can close this page and go back to your desk.";

/// Opens the system's browser, and listens for it on `tasks`.
#[derive(Debug)]
pub struct SystemBrowser {
    tasks: Handle,
    reports: SyncSender<Report>,
    listening: Mutex<JoinSet<io::Result<()>>>,
}

/// Where the browser comes back to, and who hears of it.
#[derive(Clone)]
struct Way {
    redirect: Url,
    reports: SyncSender<Report>,
}

impl SystemBrowser {
    /// A browser that comes back through `reports`.
    #[must_use]
    pub fn new(tasks: Handle, reports: SyncSender<Report>) -> Self {
        Self {
            tasks,
            reports,
            listening: Mutex::default(),
        }
    }

    /// Listens for `redirect`, in `servers`. Returns it with its port.
    fn serve(&self, redirect: &Url, servers: &mut JoinSet<io::Result<()>>) -> io::Result<Url> {
        let port = redirect.port().unwrap_or(0);
        let ipv4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = ipv4.local_addr()?.port();
        // Browsers may take `localhost` for either address, so nobody else may have this one.
        let ipv6 = match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => return Err(error),
            // Some computers have no IPv6.
            bound => bound.ok(),
        };
        let mut redirect = redirect.clone();
        redirect
            .set_port(Some(port))
            .map_err(|()| io::ErrorKind::InvalidInput)?;
        let way = Way {
            redirect: redirect.clone(),
            reports: self.reports.clone(),
        };
        let app = Router::new().fallback(back).with_state(way);
        let _tasks = self.tasks.enter();
        for listener in [Some(ipv4), ipv6].into_iter().flatten() {
            listener.set_nonblocking(true)?;
            let listener = tokio::net::TcpListener::from_std(listener)?;
            servers.spawn(axum::serve(listener, app.clone()).into_future());
        }
        Ok(redirect)
    }
}

/// The browser came back.
async fn back(State(way): State<Way>, uri: Uri) -> impl IntoResponse {
    if uri.path() != way.redirect.path() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut url = way.redirect;
    url.set_query(uri.query());
    tell(&way.reports, Report::Redirected(url));
    ([(header::CACHE_CONTROL, "no-store")], Html(BACK)).into_response()
}

impl Browser for SystemBrowser {
    fn listen(&self, redirect: &Url) -> Result<Url, BrowserError> {
        let mut listening = lock(&self.listening);
        // The port of an earlier sign-in is free once that has ended.
        self.tasks.block_on(listening.shutdown());
        self.serve(redirect, &mut listening)
            .map_err(|error| BrowserError(format!("cannot listen on {redirect}: {error}")))
    }

    fn stop(&self) {
        lock(&self.listening).abort_all();
    }

    fn open(&self, page: &Url) -> Result<(), BrowserError> {
        // `pnpm test:sign-in` is the browser. Release builds do not have this.
        #[cfg(debug_assertions)]
        if let Ok(test) = std::env::var("QORDIA_TEST_BROWSER") {
            #[expect(
                clippy::disallowed_methods,
                reason = "a stand-in for the user's browser, on loopback"
            )]
            let visit = reqwest::Client::new().post(test).body(page.to_string());
            self.tasks.spawn(visit.send());
            return Ok(());
        }
        webbrowser::open(page.as_str()).map_err(|error| BrowserError(error.to_string()))
    }
}
