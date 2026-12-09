//! The tunnel against a proxy of the test's own, on loopback.

use std::sync::Mutex;

use tokio::io::AsyncReadExt;

use super::*;

/// A proxy that sends every tunnel to `server`, whatever it is asked for, once it has the
/// `Proxy-Authorization` it wants, if any. It keeps what each request held.
struct Proxy {
    address: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Proxy {
    async fn start(wants: Option<&'static str>, server: SocketAddr) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&asked);
        tokio::spawn(async move {
            for _ in 0..16 {
                let (client, _) = listener.accept().await.unwrap();
                tokio::spawn(answer(client, wants, server, Arc::clone(&kept)));
            }
        });
        Self { address, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// Answers one `CONNECT` from `client`, as [`Proxy`] does.
async fn answer(
    mut client: TcpStream,
    wants: Option<&'static str>,
    server: SocketAddr,
    kept: Arc<Mutex<Vec<String>>>,
) {
    let (head, _) = head::read(&mut client).await.unwrap();
    let head = String::from_utf8(head).unwrap();
    kept.lock().unwrap().push(head.clone());
    let given = |wants: &str| head.contains(&format!("Proxy-Authorization: {wants}\r\n"));
    if wants.is_some_and(|wants| !given(wants)) {
        let refusal = b"HTTP/1.1 407 No\r\nProxy-Authenticate: Basic\r\nConnection: close\r\n\r\n";
        client.write_all(refusal).await.unwrap();
        return;
    }
    let mut server = TcpStream::connect(server).await.unwrap();
    client.write_all(ESTABLISHED).await.unwrap();
    tokio::io::copy_bidirectional(&mut client, &mut server)
        .await
        .ok();
}

/// A server that sends back what it gets.
async fn echo() -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for _ in 0..16 {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                tokio::io::copy(&mut read, &mut write).await
            });
        }
    });
    address
}

fn tunnel(proxy: &str) -> Tunnel {
    Tunnel::through(proxy).unwrap()
}

/// Asks `tunnel` for a connection to `target` with `authorization`, and returns its answer and
/// the connection.
async fn ask(tunnel: &Tunnel, target: &str, authorization: &str) -> (String, TcpStream) {
    let mut client = TcpStream::connect(tunnel.address).await.unwrap();
    let request = upstream::connect(target, Some(authorization));
    client.write_all(request.as_bytes()).await.unwrap();
    let (head, _) = head::read(&mut client).await.unwrap();
    (String::from_utf8(head).unwrap(), client)
}

fn secret(tunnel: &Tunnel) -> String {
    basic(USER, tunnel.secret.expose_secret())
}

#[tokio::test]
async fn a_client_with_the_secret_reaches_its_server_through_the_proxy() {
    let proxy = Proxy::start(Some("Basic dTpw"), echo().await).await;
    let tunnel = tunnel(&format!("http://u:p@{}", proxy.address));
    let (answer, mut client) = ask(&tunnel, "state.qordia.test:443", &secret(&tunnel)).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    client.write_all(b"hello").await.unwrap();
    let mut back = [0; 5];
    client.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"hello");
    let asked = proxy.asked();
    assert!(
        asked[0].starts_with("CONNECT state.qordia.test:443 HTTP/1.1\r\n"),
        "{asked:?}"
    );
}

#[tokio::test]
async fn a_program_without_the_secret_gets_nowhere() {
    let proxy = Proxy::start(None, echo().await).await;
    let tunnel = tunnel(&format!("http://{}", proxy.address));
    let (answer, _) = ask(&tunnel, "state.qordia.test:443", "Basic cW9yZGlhOndyb25n").await;
    assert!(answer.starts_with("HTTP/1.1 407"), "{answer}");
    assert_eq!(proxy.asked(), Vec::<String>::new());
    assert!(!format!("{tunnel:?}").contains(tunnel.secret.expose_secret()));
}

#[tokio::test]
async fn a_proxy_that_refuses_the_credentials_fails_the_connection() {
    let proxy = Proxy::start(Some("Basic other"), echo().await).await;
    let tunnel = tunnel(&format!("http://u:p@{}", proxy.address));
    let (answer, _) = ask(&tunnel, "state.qordia.test:443", &secret(&tunnel)).await;
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    assert_eq!(proxy.asked().len(), 1, "Basic is sent once");
}

#[tokio::test]
async fn a_proxy_that_refuses_negotiate_is_asked_with_ntlm() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    // Offers both, and refuses every token, on one connection.
    let asked = tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut asked = Vec::new();
        for _ in 0..3 {
            let (head, _) = head::read(&mut client).await.unwrap();
            asked.push(String::from_utf8(head).unwrap());
            let refusal = b"HTTP/1.1 407 No\r\nProxy-Authenticate: Negotiate, NTLM\r\n\
                Content-Length: 0\r\n\r\n";
            client.write_all(refusal).await.unwrap();
        }
        asked
    });
    let tunnel = tunnel(&format!("http://{address}"));
    let (answer, _) = ask(&tunnel, "state.qordia.test:443", &secret(&tunnel)).await;
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    let scheme = |head: &String| {
        let mut lines = head.lines();
        let value = lines.find_map(|line| line.strip_prefix("Proxy-Authorization: "));
        value
            .and_then(|value| value.split(' ').next())
            .map(ToOwned::to_owned)
    };
    let schemes: Vec<_> = asked.await.unwrap().iter().map(scheme).collect();
    let ntlm = Some("NTLM".to_owned());
    assert_eq!(schemes, [None, Some("Negotiate".to_owned()), ntlm]);
}

#[tokio::test]
async fn a_proxy_out_of_reach_fails_the_connection() {
    let tunnel = tunnel(&unreachable());
    let (answer, _) = ask(&tunnel, "state.qordia.test:443", &secret(&tunnel)).await;
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
}

#[tokio::test]
async fn the_tunnel_takes_so_many_connections_at_once() {
    let tunnel = tunnel("http://127.0.0.1:9");
    let mut waiting = Vec::new();
    for _ in 0..Limit::Tunnels.max() {
        waiting.push(TcpStream::connect(tunnel.address).await.unwrap());
    }
    let mut one_more = TcpStream::connect(tunnel.address).await.unwrap();
    let mut read = [0; 1];
    let closed = tokio::time::timeout(Duration::from_secs(5), one_more.read(&mut read)).await;
    assert!(matches!(closed, Ok(Ok(0) | Err(_))), "{closed:?}");
    // The last that fit is served.
    let last = waiting.last_mut().unwrap();
    last.write_all(b"CONNECT a.test:443 HTTP/1.1\r\n\r\n")
        .await
        .unwrap();
    let (answer, _) = head::read(last).await.unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 407"));
}

#[test]
fn only_the_secret_itself_is_the_secret() {
    assert!(same(b"abc", b"abc"));
    assert!(!same(b"abd", b"abc"));
    assert!(!same(b"ab", b"abc"));
    assert!(!same(b"abcd", b"abc"));
    assert!(!same(b"", b"abc"));
}

#[test]
fn the_secret_shows_nowhere() {
    let network = crate::network::Network::cut_off();
    let client = network.client(
        reqwest::redirect::Policy::none(),
        Duration::from_secs(1),
        crate::network::Connections::Kept,
        None,
    );
    let tunnel = &network.tunnel;
    for shown in [format!("{network:?}"), format!("{:?}", client.unwrap())] {
        assert!(!shown.contains(tunnel.secret.expose_secret()), "{shown}");
        assert!(!shown.contains(&secret(tunnel)[6..]), "{shown}");
    }
}

#[test]
fn only_https_away_from_loopback_goes_through_the_tunnel() {
    let tunneled = |url: &str| tunneled(&url.parse().unwrap());
    assert!(tunneled("https://state.qordia.test/"));
    assert!(tunneled("https://10.0.0.1:8443/"));
    for direct in [
        "https://localhost:8443/",
        "https://LOCALHOST/",
        "https://127.0.0.1/",
        "https://127.1.2.3/",
        "https://[::1]:8443/",
        "http://state.qordia.test/",
    ] {
        assert!(!tunneled(direct), "{direct}");
    }
}

#[tokio::test]
async fn a_client_keeps_its_tunnel_once_its_network_is_gone() {
    let proxy = Proxy::start(None, echo().await).await;
    let tunnel = tunnel(&format!("http://{}", proxy.address));
    let network = crate::network::Network::through(tunnel);
    let client = network.client(
        reqwest::redirect::Policy::none(),
        Duration::from_secs(10),
        crate::network::Connections::Kept,
        None,
    );
    drop(network);
    // The echo server is no TLS server, so the request fails once through the proxy.
    let sent = client
        .unwrap()
        .get("https://state.qordia.test/")
        .send()
        .await;
    assert!(sent.is_err());
    let asked = proxy.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].starts_with("CONNECT state.qordia.test:443 HTTP/1.1\r\n"));
}
