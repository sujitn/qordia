//! The reference state service: the protocol in `schemas/state-api.yaml` over Postgres. The desk
//! decides which edit wins, so the service shares only the keys, limits and stores of
//! `qordia-workspace`.
//!
//! Composition root. `docs/state-service.md` says how to run it.
#![forbid(unsafe_code)]

mod access;
mod api;
mod audit;
mod refusal;
#[cfg(test)]
mod tests;

use std::env;
use std::error::Error;
use std::io;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch, Network};
use qordia_adapter_postgres::PostgresStore;
use qordia_core::{Clean, Clock, Timestamp, describe};
use tokio::net::TcpListener;

use access::{Access, Keys};
use audit::{Records, to_stdout};

struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::EPOCH.saturating_add(UNIX_EPOCH.elapsed().unwrap_or_default())
    }
}

fn main() -> ExitCode {
    let log = tracing_subscriber::fmt().with_writer(|| Clean(io::stderr()));
    log.init();
    if let Err(error) = serve() {
        tracing::error!("{}", describe(&*error));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn serve() -> Result<(), Box<dyn Error>> {
    let setting = |name| env::var(name).map_err(|_| format!("{name} is not set"));
    // Opened and dropped outside the tasks, as the Postgres client may not block one.
    let store = Arc::new(PostgresStore::open(&setting("DATABASE_URL")?)?);
    let clock = Arc::new(SystemClock);
    let issuer = setting("QORDIA_ISSUER")?;
    let records = Records::new(issuer.clone(), clock.clone(), to_stdout()?);
    let access = Access {
        issuer,
        audience: setting("QORDIA_AUDIENCE")?,
        fetch: HttpFetch::new(&Network::new(&[], &[])?, FETCH_TIMEOUT)?,
        clock: clock.clone(),
        keys: Mutex::new(Keys {
            asked: Timestamp::EPOCH,
            document: None,
        }),
    };
    let service = api::router(store.id()?, store.clone(), access, records);
    let listen = setting("QORDIA_LISTEN")?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let listener = TcpListener::bind(&listen).await?;
        tracing::info!("listening on {listen}");
        axum::serve(listener, service).await
    })?;
    Ok(())
}
