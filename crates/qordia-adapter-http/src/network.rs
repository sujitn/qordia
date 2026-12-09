//! `Network`: every HTTP client of the desk is made here, so they all follow the computer's own
//! network settings. ADR 0012.

use std::sync::Arc;
use std::time::Duration;

use reqwest::redirect::Policy;
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;

/// How the desk reaches servers: TLS that trusts what the operating system trusts.
#[derive(Debug)]
pub struct Network {
    tls: ClientConfig,
}

/// Why the desk cannot reach the network at all.
#[derive(Debug, thiserror::Error)]
#[error("cannot set up the network: {0}")]
pub struct NetworkError(String);

impl Network {
    /// The network as the operating system sees it: its certificate checks, which trust the roots
    /// IT installs on the computer.
    ///
    /// # Errors
    ///
    /// [`NetworkError`] when the operating system's certificate checks cannot be used.
    pub fn new() -> Result<Self, NetworkError> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .and_then(BuilderVerifierExt::with_platform_verifier)
            .map_err(|error| NetworkError(error.to_string()))?
            .with_no_client_auth();
        Ok(Self { tls })
    }

    /// A client that follows `redirects`, gives up on a request after `timeout`, and keeps its
    /// connections as `connections` says. With `silence`, it also gives up on a server that takes
    /// that long to connect or to send the next bytes, even on a request given longer.
    ///
    /// # Errors
    ///
    /// [`NetworkError`] when the client cannot be made.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place a client is made (ADR 0012)"
    )]
    pub(crate) fn client(
        &self,
        redirects: Policy,
        timeout: Duration,
        connections: Connections,
        silence: Option<Duration>,
    ) -> Result<reqwest::Client, NetworkError> {
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(self.tls.clone())
            .redirect(redirects)
            .timeout(timeout);
        let client = match connections {
            Connections::Kept => client,
            Connections::Briefly => client.pool_idle_timeout(BRIEFLY),
            Connections::EachRequest => client.pool_max_idle_per_host(0),
        };
        let client = match silence {
            Some(silence) => client.connect_timeout(silence).read_timeout(silence),
            None => client,
        };
        client
            .build()
            .map_err(|error| NetworkError(error.to_string()))
    }
}

/// How long a client keeps a connection open for its next request to the same server.
#[derive(Clone, Copy)]
pub(crate) enum Connections {
    Kept,
    /// For [`BRIEFLY`]: requests sent back to back share one, but none goes out on one that has
    /// idled long enough for the server to be closing it.
    Briefly,
    EachRequest,
}

/// Well short of the 5 s a Node server keeps an idle connection open.
const BRIEFLY: Duration = Duration::from_secs(1);
