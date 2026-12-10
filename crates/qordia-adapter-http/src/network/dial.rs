//! Connections to a server by its name, for what does not go through `reqwest`: the tunnel's, and
//! syslog's.

use core::time::Duration;
use std::io;

use tokio::net::{TcpStream, lookup_host};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

/// How long a connection to one address of a server may go unanswered before the next is tried as
/// well, as RFC 8305 has it. A server on `localhost` may listen on 127.0.0.1 alone, and Windows
/// takes two seconds to say that `::1` refused.
const STAGGER: Duration = Duration::from_millis(250);

/// Most addresses of one name tried.
const ADDRESSES: usize = 4;

/// A connection to `host` at `port`, made `within`: to its first address, then to each next one
/// as well while none has answered within [`STAGGER`].
pub(crate) async fn dial(host: &str, port: u16, within: Duration) -> io::Result<TcpStream> {
    let deadline = Instant::now() + within;
    let found = timeout_at(deadline, lookup_host((host, port))).await;
    let found = found.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    let mut tries = JoinSet::new();
    let none = format!("`{host}` has no address");
    let mut failed = io::Error::new(io::ErrorKind::NotFound, none);
    for address in found.take(ADDRESSES) {
        tries.spawn(TcpStream::connect(address));
        let next = (Instant::now() + STAGGER).min(deadline);
        if let Some(stream) = first(&mut tries, next, &mut failed).await {
            return answered(stream);
        }
    }
    if let Some(stream) = first(&mut tries, deadline, &mut failed).await {
        return answered(stream);
    }
    if tries.is_empty() {
        return Err(failed);
    }
    Err(io::ErrorKind::TimedOut.into())
}

/// The first connection that `tries` make by `until`. Why the last that failed did is kept in
/// `failed`.
async fn first(
    tries: &mut JoinSet<io::Result<TcpStream>>,
    until: Instant,
    failed: &mut io::Error,
) -> Option<TcpStream> {
    while let Ok(Some(done)) = timeout_at(until, tries.join_next()).await {
        match done.map_err(io::Error::from) {
            Ok(Ok(stream)) => return Some(stream),
            Ok(Err(error)) | Err(error) => *failed = error,
        }
    }
    None
}

/// `stream`, which sends each write as it comes.
fn answered(stream: TcpStream) -> io::Result<TcpStream> {
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// `host:port`, with an IPv6 address in brackets.
pub(crate) fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn an_address_goes_in_brackets() {
        assert_eq!(authority("::1", 443), "[::1]:443");
        assert_eq!(authority("a.test", 443), "a.test:443");
    }

    #[tokio::test]
    async fn a_name_whose_first_address_refuses_is_reached_at_the_next() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();
        // `localhost` may be `::1` first, where nothing listens.
        let stream = dial("localhost", port, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(stream.peer_addr().unwrap(), listener.local_addr().unwrap());
        let took = started.elapsed();
        assert!(
            took < Duration::from_secs(1),
            "the next address is tried too: {took:?}"
        );
    }

    #[tokio::test]
    async fn a_name_that_takes_no_connection_says_why() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let refused = dial("127.0.0.1", port, Duration::from_secs(5))
            .await
            .unwrap_err();
        assert_ne!(refused.kind(), io::ErrorKind::TimedOut);
    }
}
