//! Where telemetry, audit records and crash reports go, as policy sets it.

use qordia_manifest::check_network;
pub use qordia_types::policy_v1::TelemetryMode;
use url::{Host, Url};

/// How much telemetry the runtime sends, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelemetryPolicy {
    /// How much: never [`TelemetryMode::Off`].
    pub mode: TelemetryMode,
    /// The base URL of the collector's OTLP/HTTP receiver.
    pub endpoint: Url,
}

impl TelemetryPolicy {
    /// Whether it wants metrics every minute, beside the heartbeat: with `metrics` or more.
    #[must_use]
    pub fn metrics(&self) -> bool {
        self.mode >= TelemetryMode::Metrics
    }

    /// Whether it wants traces: with `full` only.
    #[must_use]
    pub fn traces(&self) -> bool {
        self.mode == TelemetryMode::Full
    }
}

/// Where audit records go, beside the audit file: an entry of `AuditSinks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuditDestination {
    /// A syslog server, over TLS or plain TCP.
    Syslog {
        /// Its host name or address, an IPv6 one without brackets.
        host: String,
        /// Its port.
        port: u16,
        /// Whether over TLS.
        tls: bool,
    },
    /// An OpenTelemetry collector, which takes them as logs at `/v1/logs` under this URL.
    Otlp(Url),
    /// A Splunk HTTP Event Collector, at `/services/collector/event` under this URL.
    Splunk(Url),
    /// A server that takes them as JSON, one per line, posted to this URL.
    Lines(Url),
}

impl AuditDestination {
    /// An entry of `AuditSinks`, such as `syslog+tls://siem.acme.example:6514`.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        if let Some(rest) = raw.strip_prefix("syslog+tls://") {
            return syslog(raw, rest, true);
        }
        if let Some(rest) = raw.strip_prefix("syslog+tcp://") {
            return syslog(raw, rest, false);
        }
        if let Some(rest) = raw.strip_prefix("otlp+") {
            return web(rest).map(Self::Otlp);
        }
        if let Some(rest) = raw.strip_prefix("splunk+") {
            return web(rest).map(Self::Splunk);
        }
        web(raw).map(Self::Lines)
    }
}

/// The address of a syslog server, `host:port` or `host` for the usual port.
fn syslog(raw: &str, address: &str, tls: bool) -> Result<AuditDestination, String> {
    let unreadable = || format!("`{raw}` is not syslog+tls:// or syslog+tcp://, then host:port");
    // A scheme with no usual port, so that the port is kept whatever it is.
    let url = Url::parse(&format!("syslog://{address}")).map_err(|_| unreadable())?;
    let host = match url.host() {
        Some(Host::Ipv6(address)) => address.to_string(),
        host => host.map(|host| host.to_string()).unwrap_or_default(),
    };
    let plain = matches!(url.path(), "" | "/")
        && url.query().is_none()
        && url.fragment().is_none()
        && !has_user(&url);
    if host.is_empty() || !plain {
        return Err(unreadable());
    }
    let usual = if tls { 6514 } else { 514 };
    Ok(AuditDestination::Syslog {
        host,
        port: url.port().unwrap_or(usual),
        tls,
    })
}

/// A URL the runtime may post to: https, or http on localhost, with no user or password, which
/// belong in the computer's credential store.
pub(crate) fn web(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("`{raw}` is not a URL ({error})"))?;
    check_network(&url).map_err(|_| format!("`{raw}` is not https, or http on localhost"))?;
    if has_user(&url) {
        return Err(format!("`{raw}` has a user or a password"));
    }
    Ok(url)
}

fn has_user(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syslog(host: &str, port: u16, tls: bool) -> AuditDestination {
        AuditDestination::Syslog {
            host: host.to_owned(),
            port,
            tls,
        }
    }

    #[test]
    fn each_mode_adds_to_the_one_before() {
        let endpoint = Url::parse("https://otel.acme.example:4318/").unwrap();
        let wants = |mode| {
            let policy = TelemetryPolicy {
                mode,
                endpoint: endpoint.clone(),
            };
            (policy.metrics(), policy.traces())
        };
        assert_eq!(wants(TelemetryMode::Heartbeat), (false, false));
        assert_eq!(wants(TelemetryMode::Metrics), (true, false));
        assert_eq!(wants(TelemetryMode::Full), (true, true));
    }

    #[test]
    fn each_kind_of_destination_reads() {
        let url = |raw: &str| Url::parse(raw).unwrap();
        let cases = [
            (
                "syslog+tls://siem.acme.example:6514",
                syslog("siem.acme.example", 6514, true),
            ),
            (
                "syslog+tls://siem.acme.example",
                syslog("siem.acme.example", 6514, true),
            ),
            ("syslog+tcp://10.0.0.5/", syslog("10.0.0.5", 514, false)),
            ("syslog+tls://[::1]:443", syslog("::1", 443, true)),
            (
                "otlp+https://otel.acme.example:4318/",
                AuditDestination::Otlp(url("https://otel.acme.example:4318/")),
            ),
            (
                "splunk+http://localhost:8088",
                AuditDestination::Splunk(url("http://localhost:8088")),
            ),
            (
                "https://audit.acme.example/in",
                AuditDestination::Lines(url("https://audit.acme.example/in")),
            ),
        ];
        for (raw, destination) in cases {
            assert_eq!(AuditDestination::parse(raw), Ok(destination), "{raw}");
        }
    }

    #[test]
    fn a_destination_that_could_leak_or_cannot_be_reached_is_refused() {
        for raw in [
            "http://audit.acme.example/in",
            "otlp+http://otel.acme.example:4318/",
            "https://user:pw@audit.acme.example/",
            "syslog+tls://siem.acme.example:6514/path",
            "syslog+udp://siem.acme.example:514",
            "syslog+tls://",
            "ftp://audit.acme.example/",
            "siem.acme.example:6514",
        ] {
            assert!(AuditDestination::parse(raw).is_err(), "{raw}");
        }
    }
}
