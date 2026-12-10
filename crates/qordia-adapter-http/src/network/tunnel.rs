//! The desk's tunnel. Every client sends its https requests to it over loopback, with a secret,
//! and it opens each connection as the computer's settings say: through proxies, signing in to
//! them as the user, or direct. TLS stays end to end, so it never sees what the requests hold.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use qordia_auth::{ExposeSecret as _, SecretString};
use qordia_core::Limit;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;
use url::{Host, Url};

mod head;
mod hops;
mod route;
#[cfg(test)]
mod tests;
mod upstream;

use head::Connect;
use route::{Routes, Upstream};

use crate::network::dial::authority;

/// The name clients give with the secret.
const USER: &str = "qordia";

/// How long a client may take to say where to.
const ASKING: Duration = Duration::from_secs(10);

/// How long opening one connection may take, proxies and signing in to them included.
const OPENING: Duration = Duration::from_secs(30);

/// Threads that may wait on the system at once, as for a PAC file or a domain controller.
const BLOCKING: usize = 4;

const ESTABLISHED: &[u8] = b"HTTP/1.1 200 Connection established\r\n\r\n";
const BAD_REQUEST: &[u8] = b"HTTP/1.1 400 Bad Request\r\n\r\n";
const STRANGER: &[u8] = b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n";
const BAD_GATEWAY: &[u8] = b"HTTP/1.1 502 Bad Gateway\r\n\r\n";

/// Why a connection through the tunnel failed. Its client sees only that it did.
#[derive(Debug, thiserror::Error)]
enum TunnelError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("it took too long")]
    TimedOut,
    #[error("what came is no HTTP")]
    Garbled,
    #[error("the proxy refused with {0}")]
    Refused(u16),
    #[error("cannot sign in to the proxy: {0}")]
    SignIn(String),
    #[error("a program without the tunnel's secret tried to use it")]
    Stranger,
    #[error("no way to the server")]
    NoWay,
}

/// The tunnel, which serves until it is dropped.
#[derive(Debug)]
pub(super) struct Tunnel {
    address: SocketAddr,
    secret: SecretString,
    runtime: Option<Runtime>,
}

/// What every connection through the tunnel needs.
struct Shared {
    routes: Routes,
    /// The `Proxy-Authorization` that clients send.
    expected: Vec<u8>,
}

impl Tunnel {
    /// Starts the tunnel, to take the ways the computer's settings give.
    pub(super) fn for_computer() -> io::Result<Self> {
        Self::start(Routes::of_computer())
    }

    /// Starts the tunnel, to take every connection through `proxy`, as `HTTPS_PROXY` would.
    #[cfg(test)]
    pub(super) fn through(proxy: &str) -> io::Result<Self> {
        let rules = hyper_util::client::proxy::matcher::Matcher::builder().https(proxy);
        Self::start(Routes::Rules(Box::new(rules.build())))
    }

    /// Starts the tunnel on a loopback port of its own, with its own threads, to take the ways
    /// that `routes` gives.
    fn start(routes: Routes) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(BLOCKING)
            .thread_name("qordia-tunnel")
            .enable_all()
            .build()?;
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let secret = URL_SAFE_NO_PAD.encode(random);
        let shared = Arc::new(Shared {
            routes,
            expected: basic(USER, &secret).into_bytes(),
        });
        runtime.spawn(serve(listener, shared));
        Ok(Self {
            address,
            secret: secret.into(),
            runtime: Some(runtime),
        })
    }

    /// The proxy a client sets to send its https requests through `tunnel`, which runs as long as
    /// the client does.
    pub(super) fn proxy(tunnel: &Arc<Self>) -> reqwest::Proxy {
        let kept = Arc::clone(tunnel);
        let proxy = reqwest::Proxy::custom(move |url| {
            tunneled(url).then(|| format!("http://{}", kept.address))
        });
        proxy.basic_auth(USER, tunnel.secret.expose_secret())
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // Without waiting, so that it may be dropped on any thread, an async one included.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Whether a request to `url` goes through the tunnel: one over https, unless to loopback. The
/// desk sends nothing else over http.
fn tunneled(url: &Url) -> bool {
    let loopback = match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    url.scheme() == "https" && !loopback
}

/// `Proxy-Authorization` for `user` with `password`.
fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{user}:{password}")))
}

/// A proxy's URL at a loopback port that nothing listens on.
#[cfg(test)]
pub(super) fn unreachable() -> String {
    let closed = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    format!("http://{}", closed.local_addr().unwrap())
}

/// Takes connections until the tunnel's runtime shuts down. Past [`Limit::Tunnels`] at once, a
/// connection is closed at once, and its request fails as if the server could not be reached.
async fn serve(listener: std::net::TcpListener, shared: Arc<Shared>) {
    let listener = match TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => return tracing::error!(%error, "the desk's tunnel cannot listen"),
    };
    let connections = Arc::new(Semaphore::new(Limit::Tunnels.max()));
    // The one loop that lasts as long as the desk.
    loop {
        let client = match listener.accept().await {
            Ok((client, _)) => client,
            Err(error) => {
                tracing::warn!(%error, "the desk's tunnel cannot take a connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&connections).try_acquire_owned() else {
            tracing::warn!(most = Limit::Tunnels.max(), "the desk's tunnel is full");
            continue;
        };
        let shared = Arc::clone(&shared);
        tokio::spawn(async move {
            if let Err(error) = relay(client, &shared).await {
                tracing::warn!(%error, "a connection through the desk's tunnel failed");
            }
            drop(permit);
        });
    }
}

/// Serves one client: reads where it goes, opens the way there, and copies both ways.
async fn relay(mut client: TcpStream, shared: &Shared) -> Result<(), TunnelError> {
    client.set_nodelay(true)?;
    let asked = tokio::time::timeout(ASKING, head::read(&mut client)).await;
    let (head, early) = asked.map_err(|_| TunnelError::TimedOut)??;
    let Some(connect) = head::connect(&head) else {
        client.write_all(BAD_REQUEST).await?;
        return Err(TunnelError::Garbled);
    };
    let given = connect.authorization.as_deref().unwrap_or_default();
    if !same(given, &shared.expected) {
        client.write_all(STRANGER).await?;
        return Err(TunnelError::Stranger);
    }
    let opened = tokio::time::timeout(OPENING, open(&connect, &shared.routes)).await;
    let (mut server, late) = match opened.unwrap_or(Err(TunnelError::TimedOut)) {
        Ok(opened) => opened,
        Err(error) => {
            client.write_all(BAD_GATEWAY).await?;
            return Err(error);
        }
    };
    client.write_all(ESTABLISHED).await?;
    client.write_all(&late).await?;
    server.write_all(&early).await?;
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

/// A connection to where `connect` asks, by the first of the ways `routes` gives that works, and
/// what a proxy sent after its answer.
async fn open(connect: &Connect, routes: &Routes) -> Result<(TcpStream, Vec<u8>), TunnelError> {
    let mut failed = TunnelError::NoWay;
    for way in routes.to(&connect.host, connect.port).await {
        let opened = match &way {
            Upstream::Direct => upstream::dial(&connect.host, connect.port)
                .await
                .map(|server| (server, Vec::new())),
            Upstream::Proxy { hop, basic } => {
                let target = authority(&connect.host, connect.port);
                upstream::through(hop, basic.as_deref(), &target).await
            }
        };
        match opened {
            Ok(opened) => return Ok(opened),
            Err(error) => {
                tracing::debug!(%error, "one way to a server failed, so the next is tried");
                failed = error;
            }
        }
    }
    Err(failed)
}

/// Whether `given` is `expected`, taking as long whatever it holds.
fn same(given: &[u8], expected: &[u8]) -> bool {
    let differ = given
        .iter()
        .zip(expected)
        .fold(0, |differ, (a, b)| differ | (a ^ b));
    given.len() == expected.len() && differ == 0
}
