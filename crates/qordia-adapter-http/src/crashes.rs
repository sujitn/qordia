//! Crash dumps, sent to the place machine policy names (`CrashReportUrl`) as Crashpad sends
//! them: a multipart form with the dump as `upload_file_minidump`, beside the product, its version
//! and what crashed. Never the user's name nor the computer's.

use core::time::Duration;
use std::sync::Arc;

use qordia_audit::Minidump;
use qordia_auth::SecretStore;
use qordia_core::{Limit, describe};
use qordia_runtime::{ReadError, read_file};
use reqwest::multipart::{Form, Part};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use tokio::runtime::Handle;
use url::Url;

use crate::endpoint::Token;
use crate::network::{Connections, Network};
use crate::post::sent;
use crate::queue::Refused;
use crate::{SILENCE, allowed};

/// The longest a place may take to take a small dump. A large one may take as long as the
/// slowest link takes to carry it.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// Sends crash dumps to `CrashReportUrl`.
pub struct CrashReporter {
    url: Url,
    version: String,
    client: Client,
    token: Token,
}

/// What sends crash dumps to `url`, as the runtime's `version` crashed, over `network`, with the
/// token `secrets` keep for the URL's origin. `None`, logged, if `network` cannot make a client.
#[must_use]
pub fn crash_reporter(
    url: Url,
    version: String,
    network: &Network,
    secrets: Option<&Arc<dyn SecretStore>>,
) -> Option<CrashReporter> {
    let client = network.client(
        Policy::none(),
        UPLOAD_TIMEOUT,
        Connections::Kept,
        Some(SILENCE),
    );
    let client = client
        .inspect_err(|error| tracing::error!(%error, "cannot send crash dumps"))
        .ok()?;
    let token = Token::new(&url, "Bearer", secrets.cloned());
    Some(CrashReporter {
        url,
        version,
        client,
        token,
    })
}

impl CrashReporter {
    /// Sends each of `dumps`, oldest first, on `tasks`. `done` hears of each dump the place took,
    /// or refused for good. When the place cannot take one now, it and the rest wait for the
    /// runtime's next start. It blocks until it ends, so it runs on a thread of its own, never in
    /// a task.
    pub fn send(&self, dumps: &[Minidump], tasks: &Handle, done: impl Fn(&Minidump)) {
        let place = self.url.origin().ascii_serialization();
        tracing::info!(place, dumps = dumps.len(), "crash dumps to send");
        for dump in dumps {
            match tasks.block_on(self.post(dump)) {
                Ok(()) => done(dump),
                Err(Refused::Never(reason)) => {
                    tracing::warn!(place, reason, "a crash dump is refused, and kept here");
                    done(dump);
                }
                Err(Refused::Again { reason, .. }) => {
                    tracing::warn!(place, reason, "crash dumps wait for the next start");
                    return;
                }
            }
        }
    }

    /// Posts `dump`, in the time its size allows.
    async fn post(&self, dump: &Minidump) -> Result<(), Refused> {
        let bytes =
            read_file(&dump.file, Limit::CrashDumpBytes.max()).map_err(|error| match error {
                ReadError::TooLarge { .. } => Refused::Never("it is too large to send".to_owned()),
                ReadError::Io(error) => Refused::again(format!("it cannot be read: {error}")),
            })?;
        let allowed = allowed(UPLOAD_TIMEOUT, bytes.len());
        let name = dump.file.file_name().map(|name| name.to_string_lossy());
        let part = Part::bytes(bytes).file_name(name.unwrap_or_default().into_owned());
        let part = part
            .mime_str("application/octet-stream")
            .map_err(|error| Refused::Never(describe(&error)))?;
        let form = Form::new()
            .text("prod", "Qordia")
            .text("ver", self.version.clone())
            .text("ptype", dump.of.name())
            .part("upload_file_minidump", part);
        let request = self.client.post(self.url.clone()).timeout(allowed);
        // A token that cannot be sent is put right in the keyring: the dumps wait for it.
        let response = sent(request.multipart(form), &self.token).await;
        let response = response.map_err(|refused| match refused {
            Refused::Never(reason) => Refused::again(reason),
            again @ Refused::Again { .. } => again,
        })?;
        taken(response.status())
    }
}

/// Whether the place took a dump, by its answer `status`. Only an answer that the dump itself is
/// wrong refuses it for good: after any other, it waits, as a wrong token, URL or place may be put
/// right.
fn taken(status: StatusCode) -> Result<(), Refused> {
    if status.is_success() {
        return Ok(());
    }
    let reason = format!("it answered {status}");
    match status {
        StatusCode::BAD_REQUEST
        | StatusCode::PAYLOAD_TOO_LARGE
        | StatusCode::UNSUPPORTED_MEDIA_TYPE
        | StatusCode::UNPROCESSABLE_ENTITY => Err(Refused::Never(reason)),
        _ => Err(Refused::again(reason)),
    }
}
