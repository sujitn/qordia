//! The heads the tunnel reads: a client's `CONNECT`, and a proxy's answer to one.

use std::io;

use qordia_core::Limit;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Most headers in one head.
const HEADERS: usize = 64;

/// What a client asks the tunnel for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Connect {
    pub(super) host: String,
    pub(super) port: u16,
    /// Its `Proxy-Authorization`.
    pub(super) authorization: Option<Vec<u8>>,
}

/// What a proxy answers a `CONNECT`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Answer {
    pub(super) status: u16,
    /// Each `Proxy-Authenticate`.
    pub(super) challenges: Vec<Vec<u8>>,
    /// How its body ends, or `None` when the connection ends after it: the proxy says so, or the
    /// body runs until the proxy closes.
    pub(super) body: Option<Body>,
}

/// How the body of an answer ends, on a connection that carries on after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Body {
    /// After so many bytes.
    Length(usize),
    /// After its last chunk.
    Chunked,
}

/// Reads `stream` to the end of a head of at most [`Limit::ProxyHeadBytes`]. Returns the head,
/// and what was read after it.
pub(super) async fn read<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let most = Limit::ProxyHeadBytes.max();
    let mut head = Vec::with_capacity(1024);
    let mut chunk = [0; 1024];
    // Each read takes a byte at least, or ends.
    for _ in 0..=most {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(chunk.get(..read).unwrap_or_default());
        let end = head.windows(4).position(|four| four == b"\r\n\r\n");
        if let Some(end) = end.map(|end| end + 4).filter(|end| *end <= most) {
            let rest = head.split_off(end);
            return Ok((head, rest));
        }
        if end.is_some() || head.len() > most {
            break;
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "the head is too long",
    ))
}

/// The `CONNECT` in `head`, or `None` for anything else.
pub(super) fn connect(head: &[u8]) -> Option<Connect> {
    let mut headers = [httparse::EMPTY_HEADER; HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    request.parse(head).ok()?.is_complete().then_some(())?;
    if request.method != Some("CONNECT") {
        return None;
    }
    let (host, port) = request.path?.rsplit_once(':')?;
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let port = port.parse().ok().filter(|port| *port != 0)?;
    let authorization = request
        .headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case("proxy-authorization"))
        .map(|header| header.value.to_vec());
    Some(Connect {
        host,
        port,
        authorization,
    })
}

/// The answer in `head`, or `None` if it is no HTTP answer.
pub(super) fn answer(head: &[u8]) -> Option<Answer> {
    let mut headers = [httparse::EMPTY_HEADER; HEADERS];
    let mut response = httparse::Response::new(&mut headers);
    response.parse(head).ok()?.is_complete().then_some(())?;
    let named = |name: &'static str| {
        let headers = response.headers.iter();
        headers.filter(move |header| header.name.eq_ignore_ascii_case(name))
    };
    let challenges = named("proxy-authenticate").map(|header| header.value.to_vec());
    let length = named("content-length").find_map(|header| {
        let length = core::str::from_utf8(header.value).ok()?;
        length.trim().parse().ok()
    });
    let says = |name: &'static str, option: &str| {
        named(name).any(|header| {
            let value = String::from_utf8_lossy(header.value);
            let mut options = value.split(',');
            options.any(|token| token.trim().eq_ignore_ascii_case(option))
        })
    };
    let connection = |option: &str| says("connection", option) || says("proxy-connection", option);
    // HTTP/1.0 closes, unless the answer says otherwise.
    let ends = connection("close") || (response.version == Some(0) && !connection("keep-alive"));
    let body = if says("transfer-encoding", "chunked") {
        Some(Body::Chunked)
    } else {
        length.map(Body::Length)
    };
    Some(Answer {
        status: response.code?,
        challenges: challenges.collect(),
        body: body.filter(|_| !ends),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_head_ends_at_its_blank_line() {
        let mut sent: &[u8] = b"CONNECT a.test:443 HTTP/1.1\r\nHost: a.test:443\r\n\r\nhello";
        let (head, rest) = read(&mut sent).await.unwrap();
        assert!(head.ends_with(b"\r\n\r\n"));
        assert_eq!(rest, b"hello");
    }

    #[tokio::test]
    async fn a_head_may_be_so_long_and_no_longer() {
        let most = Limit::ProxyHeadBytes.max();
        let head = |length: usize| {
            let start = b"CONNECT a.test:443 HTTP/1.1\r\nX: ";
            let mut head = start.to_vec();
            head.resize(length - 4, b'x');
            head.extend_from_slice(b"\r\n\r\n");
            head
        };
        assert!(read(&mut &head(most)[..]).await.is_ok());
        assert!(read(&mut &head(most + 1)[..]).await.is_err());
        assert!(
            read(&mut &b"CONNECT a.test:443 HTTP/1.1\r\n"[..])
                .await
                .is_err()
        );
    }

    #[test]
    fn a_connect_names_its_target_and_its_credentials() {
        let head = b"CONNECT a.test:443 HTTP/1.1\r\nProxy-Authorization: Basic eDp5\r\n\r\n";
        let asked = connect(head).unwrap();
        assert_eq!((asked.host.as_str(), asked.port), ("a.test", 443));
        assert_eq!(asked.authorization.as_deref(), Some(&b"Basic eDp5"[..]));
        let six = connect(b"CONNECT [::1]:8443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((six.host.as_str(), six.port), ("::1", 8443));
    }

    #[test]
    fn only_a_connect_to_a_port_is_a_connect() {
        for head in [
            &b"GET http://a.test/ HTTP/1.1\r\n\r\n"[..],
            b"CONNECT a.test HTTP/1.1\r\n\r\n",
            b"CONNECT a.test:0 HTTP/1.1\r\n\r\n",
            b"CONNECT a.test:443 HTTP/1.1\r\n",
        ] {
            assert_eq!(connect(head), None);
        }
    }

    #[test]
    fn an_answer_says_how_to_sign_in_and_what_follows() {
        let head = b"HTTP/1.1 407 Proxy Authentication Required\r\n\
            Proxy-Authenticate: Negotiate\r\nProxy-Authenticate: NTLM\r\n\
            Content-Length: 12\r\nProxy-Connection: Keep-Alive\r\n\r\n";
        let answer = answer(head).unwrap();
        assert_eq!(answer.status, 407);
        assert_eq!(answer.challenges, [b"Negotiate".to_vec(), b"NTLM".to_vec()]);
        assert_eq!(answer.body, Some(Body::Length(12)));
        let body = |head: &[u8]| super::answer(head).unwrap().body;
        assert_eq!(body(b"HTTP/1.1 407 No\r\nConnection: close\r\n\r\n"), None);
        assert_eq!(body(b"HTTP/1.1 407 No\r\n\r\n"), None);
        assert_eq!(body(b"HTTP/1.0 407 No\r\nContent-Length: 0\r\n\r\n"), None);
        let kept = b"HTTP/1.0 407 No\r\nProxy-Connection: Keep-Alive\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(body(kept), Some(Body::Length(0)));
        let chunked = b"HTTP/1.1 407 No\r\nTransfer-Encoding: chunked\r\nContent-Length: 9\r\n\r\n";
        assert_eq!(body(chunked), Some(Body::Chunked));
        assert_eq!(super::answer(b"SSH-2.0-OpenSSH\r\n\r\n"), None);
    }
}
