//! The log, on stderr, without secrets.

use std::io::{self, Write};

use qordia_core::redact;
use tracing::Subscriber;
use tracing_subscriber::EnvFilter;

/// Logs what `QORDIA_LOG` asks for, or else everything from `info` up.
pub(crate) fn start() {
    let filter = EnvFilter::try_from_env("QORDIA_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let log = log(filter, io::stderr);
    if let Err(error) = tracing::subscriber::set_global_default(log) {
        eprintln!("qordia: logging is off: {error}");
    }
}

fn log<W: Write + 'static>(
    filter: EnvFilter,
    out: impl Fn() -> W + Send + Sync + 'static,
) -> impl Subscriber + Send + Sync {
    let clean = move || Clean(out());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(clean)
        .finish()
}

/// Writes lines without the secrets in them.
struct Clean<W>(W);

impl<W: Write> Write for Clean<W> {
    /// The subscriber writes each line at once, so no secret is split.
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let clean = redact(&String::from_utf8_lossy(line));
        self.0.write_all(clean.as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl Write for Lines {
        fn write(&mut self, line: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(line)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn tokens_do_not_reach_the_log() {
        let lines = Lines::default();
        let out = lines.clone();
        let log = log(EnvFilter::new("info"), move || out.clone());
        let instance = "00000000-0000-0000-0000-000000000001";
        tracing::subscriber::with_default(log, || {
            tracing::info!(app = "blotter", instance, "app.launched");
            tracing::warn!(
                refresh_token = "short",
                code = 404,
                "GET /callback?code=one&state=s"
            );
            tracing::warn!("a{}", "b".repeat(40));
        });
        let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        assert!(
            text.contains(instance) && text.contains("blotter"),
            "{text}"
        );
        assert!(text.contains("code=[redacted]&state=s"), "{text}");
        for secret in ["short", "one&", "bbb"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
