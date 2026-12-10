//! Audit records sent to a syslog server over TCP, or over TLS that trusts and presents what
//! `Network` does. Syslog goes straight to the server, not through a proxy.

use core::time::Duration;
use std::sync::Arc;

use qordia_audit::Sealed;
use qordia_core::describe;
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use super::formats;
use crate::SILENCE;
use crate::network::dial::dial;
use crate::queue::{Destination, Refused};

/// The longest the end of a run waits for the server to close the connection, well within the
/// time the runtime gives its audit records as it ends.
const CLOSING: Duration = Duration::from_secs(1);

/// A syslog server, and the connection to it once there is one.
pub(super) struct Syslog {
    host: String,
    port: u16,
    tls: Option<Arc<ClientConfig>>,
    pid: u32,
    connection: Option<Connection>,
}

impl Syslog {
    /// The server at `host` and `port`, over TLS when `tls` is given, that the process `pid`
    /// sends to.
    pub(super) fn new(host: &str, port: u16, tls: Option<Arc<ClientConfig>>, pid: u32) -> Self {
        Self {
            host: host.to_owned(),
            port,
            tls,
            pid,
            connection: None,
        }
    }

    async fn connect(&self) -> Result<Connection, Refused> {
        let tcp = dial(&self.host, self.port, SILENCE).await;
        let tcp = tcp.map_err(|error| Refused::again(describe(&error)))?;
        let Some(tls) = &self.tls else {
            return Ok(Connection::new(tcp));
        };
        let name = ServerName::try_from(self.host.clone())
            .map_err(|_| Refused::Never(format!("`{}` is not a server's name", self.host)))?;
        let connecting = TlsConnector::from(Arc::clone(tls)).connect(name, tcp);
        Ok(Connection::new(in_time(
            timeout(SILENCE, connecting).await,
        )?))
    }
}

/// A connection to the server: what writes to it, and a task that reads what the server sends,
/// such as TLS session tickets, and ends when the server closes it. Data left unread would have
/// the connection reset when it closes, and the server lose what it has not read yet.
struct Connection {
    writer: Box<dyn AsyncWrite + Send + Unpin>,
    reader: JoinHandle<()>,
}

impl Connection {
    fn new(stream: impl AsyncRead + AsyncWrite + Send + 'static) -> Self {
        let (mut reader, writer) = tokio::io::split(stream);
        let reader = tokio::spawn(async move {
            let _read = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
        });
        Self {
            writer: Box::new(writer),
            reader,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Destination<Sealed> for Syslog {
    async fn deliver(&mut self, batch: &[Sealed]) -> Result<(), Refused> {
        let frames: String = batch
            .iter()
            .map(|sealed| formats::syslog(sealed, self.pid))
            .collect();
        let mut connection = match self.connection.take() {
            Some(open) if !open.reader.is_finished() => open,
            _ => self.connect().await?,
        };
        let writing = async {
            connection.writer.write_all(frames.as_bytes()).await?;
            connection.writer.flush().await
        };
        in_time(timeout(SILENCE, writing).await)?;
        // Kept only once it took the batch: one that failed starts again.
        self.connection = Some(connection);
        Ok(())
    }

    /// Ends the stream, then reads until the server closes it too, which it does once it has
    /// read everything before the end.
    async fn close(&mut self) {
        let Some(mut connection) = self.connection.take() else {
            return;
        };
        let closing = async {
            let _ended = connection.writer.shutdown().await;
            let _closed = (&mut connection.reader).await;
        };
        let _in_time = timeout(CLOSING, closing).await;
    }
}

/// What `done` gave in time, or why it did not.
fn in_time<T>(done: Result<std::io::Result<T>, tokio::time::error::Elapsed>) -> Result<T, Refused> {
    match done {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(error)) => Err(Refused::again(describe(&error))),
        Err(_) => Err(Refused::again("the syslog server took too long")),
    }
}
