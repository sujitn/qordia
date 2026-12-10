//! The log, on stderr and in the runtime's logs folder, without secrets, with each panic in it.

use std::io::{self, Write};

use qordia_adapter_audit::LogFile;
use qordia_core::{Clean, Timestamp};
use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::{OptionalWriter, Tee};

use crate::folders::Kept;

/// Logs what `QORDIA_LOG` asks for, or else everything from `info` up, and each panic, where it
/// happened and what it said: on stderr, which release builds on Windows show nowhere, and in the
/// logs folder the runtime `kept`, beside its audit folder, as the run that started at `start`.
pub(crate) fn start(kept: &Kept, start: Timestamp) {
    let filter = EnvFilter::try_from_env("QORDIA_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let folder = kept.logs();
    let lost = folder.is_none();
    let file = folder.map(|folder| LogFile::new(folder, start, std::process::id()));
    let log = log(filter, move || {
        Tee::new(io::stderr(), OptionalWriter::from(file.clone()))
    });
    if let Err(error) = tracing::subscriber::set_global_default(log) {
        eprintln!("qordia: logging is off: {error}");
    }
    if lost {
        tracing::error!(
            "cannot find the folder for local data, so the runtime keeps no log, audit file or \
             crash dump"
        );
    }
    std::panic::set_hook(Box::new(|panic| {
        let at = panic.location().map(ToString::to_string);
        let said = panic.payload_as_str().unwrap_or("nothing");
        tracing::error!(at, "the runtime panicked: {said}");
    }));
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
