//! Opening a tunnel through a proxy: `CONNECT`, signing in as it asks.

use std::io;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use qordia_core::Limit;
use qordia_sys_windows::{Negotiate, Package};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::TunnelError;
use super::head::{self, Answer, Body};
use super::hops::Hop;

/// How long the desk waits for one address of a server to take a connection.
const DIAL: Duration = Duration::from_secs(10);

/// Most addresses of one name tried in turn.
const ADDRESSES: usize = 4;

/// The ways a proxy may ask the desk to sign in as the logged-on user, the desk's first choice
/// first. Basic, with the credentials of the proxy's URL, goes with the first request instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scheme {
    /// Kerberos, or NTLM.
    Negotiate,
    Ntlm,
}

impl Scheme {
    const ALL: [Self; 2] = [Self::Negotiate, Self::Ntlm];

    const fn name(self) -> &'static str {
        match self {
            Self::Negotiate => "Negotiate",
            Self::Ntlm => "NTLM",
        }
    }

    const fn package(self) -> Package {
        match self {
            Self::Negotiate => Package::Negotiate,
            Self::Ntlm => Package::Ntlm,
        }
    }
}

/// How the desk signs in to a proxy that `offers` these schemes.
fn choose(offers: &[Scheme]) -> Option<Scheme> {
    Scheme::ALL
        .into_iter()
        .find(|scheme| offers.contains(scheme))
}

/// The scheme of each challenge in `challenges`, and the token after it. A header may hold several
/// challenges apart by commas, as `Negotiate, NTLM`. A piece such as `charset="UTF-8"` is a
/// parameter of the challenge before it, and names no scheme.
fn offers(challenges: &[Vec<u8>]) -> Vec<(Scheme, Option<Vec<u8>>)> {
    let read = |challenge: &str| {
        let challenge = challenge.trim();
        let (name, token) = challenge.split_once(' ').unwrap_or((challenge, ""));
        let scheme = Scheme::ALL
            .into_iter()
            .find(|scheme| scheme.name().eq_ignore_ascii_case(name))?;
        let token = STANDARD
            .decode(token.trim())
            .ok()
            .filter(|token| !token.is_empty());
        Some((scheme, token))
    };
    let headers = challenges
        .iter()
        .filter_map(|header| core::str::from_utf8(header).ok());
    headers
        .flat_map(|header| header.split(','))
        .filter_map(read)
        .collect()
}

/// A connection to `host` at `port`, trying [`ADDRESSES`] of its addresses in turn.
pub(super) async fn dial(host: &str, port: u16) -> Result<TcpStream, TunnelError> {
    let found = tokio::time::timeout(DIAL, tokio::net::lookup_host((host, port))).await;
    let found = found.map_err(|_| TunnelError::TimedOut)??;
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for address in found.take(ADDRESSES) {
        match tokio::time::timeout(DIAL, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Ok(Err(error)) => last = error,
            Err(_) => last = io::ErrorKind::TimedOut.into(),
        }
    }
    Err(last.into())
}

/// A tunnel to `target`, `host:port`, through the proxy `hop`, and what the proxy sent after its
/// answer. Sends `basic`, if any, with the first request, and then signs in as the user if the
/// proxy asks, by the next scheme it offers when it refuses one.
pub(super) async fn through(
    hop: &Hop,
    basic: Option<&str>,
    target: &str,
) -> Result<(TcpStream, Vec<u8>), TunnelError> {
    let mut stream = dial(&hop.host, hop.port).await?;
    let mut authorization = basic.map(ToOwned::to_owned);
    let mut sign_in = SignIn::default();
    for _ in 0..Limit::ProxyRequests.max() {
        let request = connect(target, authorization.as_deref());
        stream.write_all(request.as_bytes()).await?;
        let (head, rest) = head::read(&mut stream).await?;
        let answer = head::answer(&head).ok_or(TunnelError::Garbled)?;
        match answer.status {
            200..=299 => return Ok((stream, rest)),
            407 => {}
            status => return Err(TunnelError::Refused(status)),
        }
        authorization = Some(sign_in.answer(&answer, hop).await?);
        let skipped = match answer.body {
            Some(body) => skip(&mut stream, rest, body).await,
            None => Err(io::ErrorKind::ConnectionAborted.into()),
        };
        match skipped {
            Ok(()) => {}
            // The first token of a scheme can go on a new connection, but not the next.
            Err(_) if sign_in.next_is_first() => stream = dial(&hop.host, hop.port).await?,
            Err(error) => {
                return Err(TunnelError::SignIn(format!(
                    "the proxy's answer ends the connection the sign-in needs: {error}"
                )));
            }
        }
    }
    Err(TunnelError::SignIn(
        "the proxy asks again and again".to_owned(),
    ))
}

/// A `CONNECT` to `target`, with `authorization` for the proxy.
pub(super) fn connect(target: &str, authorization: Option<&str>) -> String {
    let authorization = authorization.map_or_else(String::new, |value| {
        format!("Proxy-Authorization: {value}\r\n")
    });
    format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{authorization}\r\n")
}

/// Signing in to one proxy as the user.
#[derive(Default)]
struct SignIn {
    /// The schemes tried, the last one perhaps under way.
    tried: Vec<Scheme>,
    /// The sign-in under way, and whether its last token was its first.
    under_way: Option<(Negotiate, bool)>,
}

impl SignIn {
    /// Whether the next token is the first of its scheme, which may go on a new connection.
    fn next_is_first(&self) -> bool {
        self.under_way.as_ref().is_none_or(|(_, first)| *first)
    }

    /// The `Proxy-Authorization` that answers `refusal` from the proxy `hop`: the next token of
    /// the sign-in under way, or the first of the next scheme the proxy offers.
    async fn answer(&mut self, refusal: &Answer, hop: &Hop) -> Result<String, TunnelError> {
        let offers = offers(&refusal.challenges);
        let last = self.tried.last().copied();
        let token = offers.iter().find(|(offer, _)| Some(*offer) == last);
        let challenge = token.and_then(|(_, token)| token.clone());
        let under_way = self.under_way.take().map(|(context, _)| context);
        let (scheme, context, challenge) =
            if let (Some(scheme), Some(context), Some(challenge)) = (last, under_way, challenge) {
                (scheme, context, Some(challenge))
            } else {
                let (scheme, context) = self.next(&offers, hop)?;
                (scheme, context, None)
            };
        let first = challenge.is_none();
        // Off the async threads, as Kerberos may ask a domain controller.
        let stepped = tokio::task::spawn_blocking(move || {
            let mut context = context;
            let token = context.step(challenge.as_deref());
            token.map(|token| (context, token)).map_err(failed)
        });
        let stepped = stepped.await;
        let (context, token) =
            stepped.map_err(|error| TunnelError::SignIn(error.to_string()))??;
        self.under_way = Some((context, first));
        Ok(format!("{} {}", scheme.name(), STANDARD.encode(token)))
    }

    /// Starts signing in to the proxy `hop` by the scheme it `offers` that comes first and is
    /// not tried yet.
    fn next(
        &mut self,
        offers: &[(Scheme, Option<Vec<u8>>)],
        hop: &Hop,
    ) -> Result<(Scheme, Negotiate), TunnelError> {
        let untried: Vec<_> = offers
            .iter()
            .map(|(scheme, _)| *scheme)
            .filter(|scheme| !self.tried.contains(scheme))
            .collect();
        let refused = if self.tried.is_empty() {
            "no way to sign in that fits"
        } else {
            "the proxy refuses the user"
        };
        let scheme = choose(&untried).ok_or_else(|| TunnelError::SignIn(refused.to_owned()))?;
        self.tried.push(scheme);
        let target = format!("HTTP/{}", hop.host);
        let context = Negotiate::new(scheme.package(), &target).map_err(failed)?;
        Ok((scheme, context))
    }
}

fn failed(error: qordia_sys_windows::SysError) -> TunnelError {
    TunnelError::SignIn(error.to_string())
}

/// Reads past the body of a proxy's answer, which ends as `body` says, and of which `read` came
/// with its head. It may be [`Limit::ProxyRefusalBytes`] long at most.
async fn skip<S: AsyncRead + Unpin>(
    stream: &mut S,
    mut read: Vec<u8>,
    body: Body,
) -> io::Result<()> {
    let most = Limit::ProxyRefusalBytes.max();
    let too_long = || io::Error::new(io::ErrorKind::InvalidData, "the answer is too long");
    // Bytes to pass over before the next chunk, or the end.
    let mut left = match body {
        Body::Length(length) if length > most => return Err(too_long()),
        Body::Length(length) => length,
        Body::Chunked => 0,
    };
    let mut passed = 0_usize;
    let mut chunk = [0; 1024];
    // Each turn passes over a byte at least, or reads one.
    for _ in 0..=3 * most {
        let over = left.min(read.len());
        read.drain(..over);
        (left, passed) = (left - over, passed.saturating_add(over));
        if left == 0 {
            match (body, next_chunk(&read)?) {
                (Body::Length(_), _) | (Body::Chunked, Some(Chunk::Last)) => return Ok(()),
                (Body::Chunked, Some(Chunk::Next { line, size })) => {
                    // The chunk, and the line end after it.
                    read.drain(..line);
                    (left, passed) = (size.saturating_add(2), passed.saturating_add(line));
                    continue;
                }
                (Body::Chunked, None) => {}
            }
        }
        if passed.saturating_add(read.len()).saturating_add(left) > most {
            return Err(too_long());
        }
        let length = stream.read(&mut chunk).await?;
        if length == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        read.extend_from_slice(chunk.get(..length).unwrap_or_default());
    }
    Err(too_long())
}

/// What starts a chunked body's `read`, which begins at a chunk.
#[derive(Debug, PartialEq, Eq)]
enum Chunk {
    /// A chunk of `size` bytes after a line of `line` bytes.
    Next { line: usize, size: usize },
    /// The last chunk, then any trailers, and a blank line.
    Last,
}

/// The chunk that `read` starts with, or `None` until more is read.
fn next_chunk(read: &[u8]) -> io::Result<Option<Chunk>> {
    match httparse::parse_chunk_size(read) {
        Ok(httparse::Status::Partial) => Ok(None),
        Ok(httparse::Status::Complete((line, 0))) => {
            let after = read.get(line..).unwrap_or_default();
            let ended =
                after.starts_with(b"\r\n") || after.windows(4).any(|four| four == b"\r\n\r\n");
            Ok(ended.then_some(Chunk::Last))
        }
        Ok(httparse::Status::Complete((line, size))) => Ok(Some(Chunk::Next {
            line,
            size: usize::try_from(size).unwrap_or(usize::MAX),
        })),
        Err(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a chunk of the answer is garbled",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kerberos_comes_before_ntlm() {
        let both = [Scheme::Ntlm, Scheme::Negotiate];
        assert_eq!(choose(&both), Some(Scheme::Negotiate));
        assert_eq!(choose(&[Scheme::Ntlm]), Some(Scheme::Ntlm));
        assert_eq!(choose(&[]), None);
    }

    #[test]
    fn a_challenge_names_its_scheme_and_perhaps_a_token() {
        let challenges = [
            b"Negotiate".to_vec(),
            b"NTLM TlRMTVNTUAACAAAA".to_vec(),
            b"Basic realm=\"proxy\"".to_vec(),
            b"Digest realm=\"proxy\"".to_vec(),
        ];
        let read = offers(&challenges);
        assert_eq!(read[0], (Scheme::Negotiate, None));
        assert_eq!(read[1].0, Scheme::Ntlm);
        assert_eq!(read[1].1.as_deref().map(<[u8]>::len), Some(12));
        assert_eq!(read.len(), 2, "Basic and Digest are not read");
        let listed = [b"Basic realm=\"a, b\", charset=\"UTF-8\", Negotiate, NTLM".to_vec()];
        let schemes: Vec<_> = offers(&listed)
            .into_iter()
            .map(|(scheme, _)| scheme)
            .collect();
        assert_eq!(schemes, [Scheme::Negotiate, Scheme::Ntlm]);
    }

    #[test]
    fn a_chunked_body_is_read_chunk_by_chunk() {
        let next = |read: &[u8]| next_chunk(read).unwrap();
        assert_eq!(
            next(b"3\r\nabc\r\n"),
            Some(Chunk::Next { line: 3, size: 3 })
        );
        assert_eq!(next(b"0\r\n\r\n"), Some(Chunk::Last));
        assert_eq!(next(b"0\r\nExpires: 0\r\n\r\n"), Some(Chunk::Last));
        assert_eq!(next(b"0\r\n"), None);
        assert_eq!(next(b"3"), None);
        assert_eq!(next(b""), None);
        assert!(next_chunk(b"zz\r\n").is_err());
    }

    #[tokio::test]
    async fn a_body_is_read_past_up_to_so_many_bytes() {
        let mut sent: &[u8] = b"c\r\n0\r\n\r\n";
        let read = skip(&mut sent, b"3\r\nab".to_vec(), Body::Chunked).await;
        assert!(read.is_ok(), "{read:?}");
        let page = format!("9c40\r\n{}\r\n", "x".repeat(40_000)).repeat(2) + "0\r\n\r\n";
        let read = skip(&mut page.as_bytes(), Vec::new(), Body::Chunked).await;
        assert!(read.is_ok(), "a page larger than a head: {read:?}");
        let most = Limit::ProxyRefusalBytes.max();
        let read = skip(&mut tokio::io::repeat(b'x'), Vec::new(), Body::Length(most)).await;
        assert!(read.is_ok(), "{read:?}");
        for (read, body) in [
            (Vec::new(), Body::Length(most + 1)),
            (b"fffffff\r\n".to_vec(), Body::Chunked),
        ] {
            let mut endless = tokio::io::repeat(b'x');
            let too_long = skip(&mut endless, read, body).await;
            assert_eq!(too_long.unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        let cut = skip(&mut &b"ab"[..], Vec::new(), Body::Length(3)).await;
        assert_eq!(cut.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_connect_carries_its_credentials() {
        assert_eq!(
            connect("a.test:443", Some("Basic eDp5")),
            "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test:443\r\nProxy-Authorization: Basic eDp5\r\n\r\n"
        );
        assert_eq!(
            connect("a.test:443", None),
            "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test:443\r\n\r\n"
        );
    }
}
