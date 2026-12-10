//! `Network`: every HTTP client of the desk is made here, so they all follow the computer's own
//! network settings. ADR 0012.

pub(crate) mod dial;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod tunnel;

use std::sync::Arc;
use std::time::Duration;

use reqwest::redirect::Policy;
use rustls::ClientConfig;
use rustls::client::ResolvesClientCert;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use rustls_platform_verifier::Verifier;
#[cfg(windows)]
use tunnel::Tunnel;

/// How the desk reaches servers: TLS that trusts what the operating system trusts, through the
/// proxies the computer's settings name. On Windows, those are found by the tunnel, which runs
/// until the last client made here is dropped. Elsewhere reqwest finds them.
#[derive(Debug)]
pub struct Network {
    tls: ClientConfig,
    #[cfg(windows)]
    tunnel: Arc<Tunnel>,
}

/// Why the desk cannot reach the network at all.
#[derive(Debug, thiserror::Error)]
#[error("cannot set up the network: {0}")]
pub struct NetworkError(String);

impl Network {
    /// The network as the operating system sees it: its certificate checks, which trust the roots
    /// IT installs on the computer, and also `roots`, each a certificate as DER. A root the system
    /// refuses is logged and left out. When a server asks, it presents the user's certificate from
    /// one of `client_issuers`, parts of issuers' names, if any qualifies. Requests go through the
    /// proxies the computer's settings name, or `HTTPS_PROXY` when it is set.
    ///
    /// # Errors
    ///
    /// [`NetworkError`] when the operating system's certificate checks cannot be used, or the
    /// tunnel to the proxies cannot start.
    pub fn new(roots: &[&[u8]], client_issuers: &[&str]) -> Result<Self, NetworkError> {
        let tls = tls(roots, client_issuers)?;
        #[cfg(windows)]
        let tunnel = Tunnel::for_computer().map_err(|error| NetworkError(error.to_string()))?;
        Ok(Self {
            tls,
            #[cfg(windows)]
            tunnel: Arc::new(tunnel),
        })
    }

    /// A network whose one proxy is out of reach, so that every request through it fails.
    #[cfg(test)]
    #[cfg(windows)]
    pub(crate) fn cut_off() -> Self {
        Self::through(Tunnel::through(&tunnel::unreachable()).unwrap())
    }

    /// A network that goes through `tunnel`.
    #[cfg(test)]
    #[cfg(windows)]
    fn through(tunnel: Tunnel) -> Self {
        Self {
            tls: tls(&[], &[]).unwrap(),
            tunnel: Arc::new(tunnel),
        }
    }

    /// TLS for a connection that is not HTTP, such as syslog's, which trusts and presents what a
    /// client does.
    pub(crate) fn tls(&self) -> Arc<ClientConfig> {
        Arc::new(self.tls.clone())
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
        let client = reqwest::Client::builder();
        #[cfg(windows)]
        let client = client.proxy(Tunnel::proxy(&self.tunnel));
        let client = client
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

/// TLS that the operating system checks, trusting `roots` too, and presenting a certificate from
/// one of `client_issuers` when a server asks.
fn tls(roots: &[&[u8]], client_issuers: &[&str]) -> Result<ClientConfig, NetworkError> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let failed = |error: rustls::Error| NetworkError(error.to_string());
    let verifier = verifier(roots, &provider).map_err(failed)?;
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    Ok(match client(client_issuers) {
        Some(resolver) => tls.with_client_cert_resolver(resolver),
        None => tls.with_no_client_auth(),
    })
}

/// The operating system's certificate checks, trusting `roots` too. If the system refuses them,
/// each it refuses is logged and left out, so that one bad entry cannot keep the desk offline.
fn verifier(roots: &[&[u8]], provider: &Arc<CryptoProvider>) -> Result<Verifier, rustls::Error> {
    let with = |roots: Vec<CertificateDer<'static>>| {
        if roots.is_empty() {
            return Verifier::new(Arc::clone(provider));
        }
        Verifier::new_with_extra_roots(roots, Arc::clone(provider))
    };
    let roots: Vec<_> = roots
        .iter()
        .map(|root| CertificateDer::from(root.to_vec()))
        .collect();
    if let Ok(verifier) = with(roots.clone()) {
        return Ok(verifier);
    }
    let accepted = roots
        .into_iter()
        .filter(|root| match with(vec![root.clone()]) {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(%error, "CustomCAs: the system refuses a CA, so it is left out");
                false
            }
        });
    with(accepted.collect())
}

/// What presents the user's client certificates from `issuers`, or `None` when it presents none.
fn client(issuers: &[&str]) -> Option<Arc<dyn ResolvesClientCert>> {
    if issuers.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        let issuers = issuers.iter().map(|issuer| (*issuer).to_owned()).collect();
        Some(Arc::new(store::Store { issuers }))
    }
    #[cfg(not(windows))]
    {
        tracing::warn!(
            "ClientCertificateIssuers is set, but this system has no client certificates yet"
        );
        None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_the_system_refuses_is_left_out() {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let root = b"not a certificate";
        let refused = vec![CertificateDer::from(root.to_vec())];
        assert!(Verifier::new_with_extra_roots(refused, Arc::clone(&provider)).is_err());
        assert!(verifier(&[root], &provider).is_ok());
    }

    #[test]
    fn no_issuers_present_no_certificate() {
        assert!(client(&[]).is_none());
    }
}
