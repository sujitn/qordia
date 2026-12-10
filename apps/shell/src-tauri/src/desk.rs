//! The desk once it runs: its ports built from the adapters, the runtime injected with them, and
//! the threads that keep it up.

use std::error::Error;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;

use qordia_adapter_http::{HttpIdp, HttpStateService, Network, SystemBrowser};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_sqlite::SqliteStore;
use qordia_adapter_tauri::{
    OsNotifier, OsPresence, OsRandom, SystemClock, TauriWindowHost, grant, hotkeys, manage_pages,
    tray, webview_crash_reports,
};
use qordia_audit::Auditor;
use qordia_auth::Report;
use qordia_core::Limit;
use qordia_manifest::{LocalMode, Manifest};
use qordia_modules::Registry;
use qordia_policy::TelemetryPolicy;
use qordia_runtime::{Ports, Runtime, StateSync};
use tauri::image::Image;
use tauri::{App, Manager};
use url::Url;

use crate::folders::Kept;
use crate::{audit, crashes, diagnostics};

/// A desk with its manifest and modules loaded, ready to start.
pub(crate) struct Desk {
    pub(crate) manifest: Manifest,
    pub(crate) modules: Registry,
    /// The modules left out, to tell the user of.
    pub(crate) left_out: Vec<String>,
    pub(crate) icon: Option<Image<'static>>,
    pub(crate) network: Network,
    /// The keyring, which keeps the user's tokens and the tokens of module registries.
    pub(crate) secrets: Arc<OsKeyring>,
    /// Started by a developer, with dev tools.
    pub(crate) dev: bool,
    /// No policy manages the computer, which the tray says.
    pub(crate) unmanaged: bool,
    /// Records what IT may have to account for.
    pub(crate) audit: Arc<Auditor>,
    /// What telemetry policy wants, if any.
    pub(crate) telemetry: Option<TelemetryPolicy>,
    /// What the runtime keeps on this computer: its logs, audit files and crash dumps.
    pub(crate) kept: Kept,
    /// Where crash dumps go: `CrashReportUrl`, if policy sets it.
    pub(crate) crash_reports: Option<Url>,
}

/// Starts `desk`'s runtime in `app`, with the threads that keep it up.
pub(crate) fn setup(app: &mut App, desk: Desk) -> Result<(), Box<dyn Error>> {
    let (ports, dues, reported) = ports(app, &desk)?;
    let runtime = Arc::new(Runtime::new(desk.manifest, desk.modules, ports).with_dev(desk.dev));
    grant(app, &runtime.access(), &runtime.module_access())?;
    app.manage(Arc::clone(&runtime));
    let (origin, keyring) = (desk.audit.origin(), &desk.secrets);
    let telemetry = desk.telemetry.as_ref();
    let metrics =
        telemetry.and_then(|it| audit::metrics(&runtime, it, origin, &desk.network, keyring));
    app.manage(metrics);
    let reports = webview_crash_reports(app.handle());
    if let Some(crashes) = desk.kept.crashes() {
        crashes::send(
            app.handle(),
            crashes,
            reports.clone(),
            desk.crash_reports,
            &desk.network,
            keyring,
        );
    }
    let kept = desk.kept;
    let diagnose = move |runtime: &Runtime| {
        diagnostics::to_downloads(&kept, reports.as_deref(), runtime.manifest().source());
    };
    tray(
        app,
        runtime.manifest(),
        &runtime.tray_commands(),
        desk.icon,
        desk.unmanaged,
        diagnose,
    )?;
    #[cfg(any(windows, target_os = "linux"))]
    register_link_scheme(app);
    runtime.left_out(&desk.left_out);
    runtime.start();
    keep_up(runtime, dues, reported)?;
    Ok(())
}

/// A runtime's ports, with where it hears that a sync is due and what sign-in reported.
type Wired = (Ports, Receiver<()>, Receiver<Report>);

/// The ports of `desk`'s runtime in `app`.
fn ports(app: &mut App, desk: &Desk) -> Result<Wired, Box<dyn Error>> {
    let pages = manage_pages(app);
    let (reports, reported) = sync_channel(Limit::QueueDepth.max());
    let tasks = tauri::async_runtime::handle().inner().clone();
    let random = Arc::new(OsRandom::default());
    let state = match desk.manifest.state().local {
        // Not the roaming folder, as Windows copies that to the user's other computers.
        LocalMode::Cache => SqliteStore::open(&app.path().app_local_data_dir()?.join("state.db"))?,
        LocalMode::Memory => SqliteStore::in_memory()?,
    };
    let remote = desk.manifest.state().remote.as_ref();
    let service = remote
        .map(|remote| HttpStateService::new(&desk.network, remote.url.clone(), tasks.clone()));
    let service = service.transpose()?;
    let (due, dues) = sync_channel(1);
    let telemetry = desk.telemetry.as_ref();
    let spans = telemetry.and_then(|it| audit::spans(it, &desk.network, &desk.secrets));
    let ports = Ports {
        host: Arc::new(TauriWindowHost::new(app.handle().clone())),
        ids: random.clone(),
        events: pages.clone(),
        notifier: Arc::new(OsNotifier::new(&app.config().identifier)),
        hotkeys: hotkeys(app.handle()),
        transport: pages,
        clock: Arc::new(SystemClock),
        idp: Arc::new(HttpIdp::new(&desk.network, tasks.clone(), reports.clone())?),
        browser: Arc::new(SystemBrowser::new(tasks, reports)),
        secrets: desk.secrets.clone(),
        presence: Arc::new(OsPresence),
        entropy: random,
        state: Arc::new(state),
        sync: service.map(|service| StateSync {
            service: Arc::new(service),
            due,
        }),
        audit: Arc::clone(&desk.audit),
        telemetry: spans,
    };
    Ok((ports, dues, reported))
}

/// Has `runtime` sync each time it is `due`, and hear what sign-in `reported`, on threads of
/// their own.
fn keep_up(runtime: Arc<Runtime>, due: Receiver<()>, reported: Receiver<Report>) -> io::Result<()> {
    let syncing = Arc::clone(&runtime);
    let thread = thread::Builder::new().name("qordia-sync".to_owned());
    thread.spawn(move || syncing.keep_synced(&due))?;
    let hearing = move || {
        for report in reported {
            runtime.on_auth_report(report);
        }
    };
    let thread = thread::Builder::new().name("qordia-sign-in".to_owned());
    thread.spawn(hearing)?;
    Ok(())
}

/// Points `qordia://` links at this binary. macOS registers schemes when the app is
/// installed (M9), not at run time.
#[cfg(any(windows, target_os = "linux"))]
fn register_link_scheme(app: &App) {
    use tauri_plugin_deep_link::DeepLinkExt;
    if let Err(error) = app.deep_link().register_all() {
        tracing::warn!(%error, "cannot register qordia:// links");
    }
}
