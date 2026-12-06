//! The Qordia runtime. A composition root only: it finds and loads the desk's manifest and
//! modules, builds the adapters, injects them into the runtime, and wires the Tauri plugins, the
//! tray and the windows. It holds no logic.
#![forbid(unsafe_code)]
// Release builds are GUI apps on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod logs;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::thread;

use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch, HttpIdp, HttpStateService, SystemBrowser};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_sqlite::SqliteStore;
use qordia_adapter_tauri::{
    OsPresence, OsRandom, SystemClock, TauriWindowHost, confirm_link, grant, keep_running_in_tray,
    manage_pages, plugin, report_failure, serve_bundles, serve_modules, show_launcher, tray,
};
use qordia_auth::{Report, desk_of};
use qordia_core::Limit;
use qordia_manifest::{LocalMode, Manifest};
use qordia_modules::Registry;
use qordia_runtime::{
    ManifestSource, Ports, Runtime, StateSync, load_bytes, load_manifest, load_modules,
    manifest_source, sign_in_link,
};
use semver::Version;
use tauri::image::Image;
use tauri::plugin::TauriPlugin;
use tauri::{App, Manager};
use url::Url;

fn main() -> ExitCode {
    logs::start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match sign_in_link(&args) {
        Some(link) => hand_over(&link),
        None => start(&args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            report_failure(&message);
            ExitCode::FAILURE
        }
    }
}

fn start(args: &[String]) -> Result<(), String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("cannot read the current folder: {e}"))?;
    let exe = std::env::current_exe().ok();
    let exe_dir = exe
        .as_deref()
        .and_then(|exe| exe.parent())
        .map_or_else(|| cwd.clone(), PathBuf::from);
    let source = manifest_source(args, &cwd, &exe_dir).map_err(|e| e.to_string())?;
    let fetch = HttpFetch::new(FETCH_TIMEOUT).map_err(|e| e.to_string())?;
    let loaded = tauri::async_runtime::block_on(load_manifest(&source, &fetch));
    let manifest = loaded.map_err(|e| e.to_string())?;
    // A desk from a link fetches nothing more until the user has confirmed it.
    if matches!(
        source,
        ManifestSource::Url {
            from_link: true,
            ..
        }
    ) {
        let origin = manifest.location().origin().ascii_serialization();
        if !confirm_link(&origin, &manifest.platform().name) {
            return Ok(());
        }
    }

    let mut context = desk_context(manifest.desk_id());
    context.config_mut().product_name = Some(manifest.platform().name.clone());
    let version = context.package_info().version.clone();
    let own = own_modules(&context);
    // At once, so a slow server holds the desk up for one fetch timeout at most.
    let (icon, modules) = tauri::async_runtime::block_on(futures_util::future::join(
        desk_icon(&manifest, &fetch),
        desk_modules(&manifest, &version, &fetch, own.as_deref()),
    ));
    if let Some(icon) = &icon {
        context.set_default_window_icon(Some(icon.clone()));
    }
    let builder = tauri::Builder::default()
        // First, so starting a desk that already runs hands over before the other plugins start.
        .plugin(single_instance())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(plugin());
    let builder = serve_bundles(builder, manifest.apps()).map_err(|e| e.to_string())?;
    let app = serve_modules(builder, modules.modules())
        .map_err(|e| e.to_string())?
        .setup(move |app| {
            // Tauri panics on a setup error, so failures are reported and end the run here.
            if let Err(error) = setup(app, manifest, modules, icon) {
                report_failure(&error.to_string());
                app.handle().exit(1);
            }
            Ok(())
        })
        .build(context)
        .map_err(|e| format!("cannot start: {e}"))?;
    app.run(keep_running_in_tray);
    Ok(())
}

/// The folder of the modules that come with the runtime, among its bundled resources, if it can
/// be found.
fn own_modules<R: tauri::Runtime>(context: &tauri::Context<R>) -> Option<PathBuf> {
    let env = tauri::Env::default();
    match tauri::utils::platform::resource_dir(context.package_info(), &env) {
        Ok(resources) => Some(resources.join("modules")),
        Err(error) => {
            tracing::warn!(%error, "cannot find the runtime's own modules");
            None
        }
    }
}

/// The modules of the desk that the runtime at `version` can load, `own` holding its own. The
/// desk starts without the rest.
async fn desk_modules(
    manifest: &Manifest,
    version: &Version,
    fetch: &HttpFetch,
    own: Option<&Path>,
) -> Registry {
    let (modules, left_out) = load_modules(manifest, version, fetch, own).await;
    for reason in &left_out {
        tracing::warn!(%reason, "a module is left out");
    }
    modules
}

/// Shows the launcher when the desk is started again, unless that brings a sign-in back.
fn single_instance<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri_plugin_single_instance::init(|app, args, _cwd| match sign_in_link(&args) {
        Some(link) => {
            if let Some(runtime) = app.try_state::<Arc<Runtime>>() {
                let runtime = Arc::clone(&runtime);
                // Off the event loop, which the runtime may be waiting for.
                tauri::async_runtime::spawn_blocking(move || {
                    runtime.on_auth_report(Report::Redirected(link));
                });
            }
        }
        None => show_launcher(app),
    })
}

/// Hands a sign-in link to the desk it is for, which ends this process.
fn hand_over(link: &Url) -> Result<(), String> {
    let desk = desk_of(link).ok_or("the sign-in link names no desk")?;
    let plugin = tauri_plugin_single_instance::init(|_app, _args, _cwd| {});
    let builder = tauri::Builder::default().plugin(plugin);
    let app = builder.build(desk_context(&desk));
    let app = app.map_err(|error| error.to_string())?;
    // The user may start the desk before they have closed the message.
    tauri_plugin_single_instance::destroy(&app);
    Err("the desk you signed in to is not running: start it, and sign in again".to_owned())
}

/// The Tauri context of a desk, which gets its own identifier beneath the runtime's
/// (docs/adr/0002).
fn desk_context<R: tauri::Runtime>(desk_id: &str) -> tauri::Context<R> {
    let mut context = context();
    let identifier = format!("{}.{desk_id}", context.config().identifier);
    context.config_mut().identifier = identifier;
    context
}

/// The runtime's Tauri context, expanded once for the whole binary: on macOS it embeds the
/// Info.plist under a fixed symbol, so a second expansion (as in the tests) would not link.
fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// The desk's icon, or `None` to keep the runtime's own when there is none or it is unusable.
async fn desk_icon(manifest: &Manifest, fetch: &HttpFetch) -> Option<Image<'static>> {
    let url = manifest.platform().icon.as_ref()?;
    let loaded = load_bytes(url, Limit::IconBytes.max(), fetch).await;
    let bytes = loaded
        .inspect_err(|error| tracing::warn!(%error, "cannot load the desk icon"))
        .ok()?;
    qordia_adapter_tauri::icon(&bytes.body)
}

fn setup(
    app: &mut App,
    manifest: Manifest,
    modules: Registry,
    icon: Option<Image<'static>>,
) -> Result<(), Box<dyn Error>> {
    let pages = manage_pages(app);
    let (reports, reported) = sync_channel(Limit::QueueDepth.max());
    let tasks = tauri::async_runtime::handle().inner().clone();
    let random = Arc::new(OsRandom::default());
    let state = match manifest.state().local {
        // Not the roaming folder, as Windows copies that to the user's other computers.
        LocalMode::Cache => SqliteStore::open(&app.path().app_local_data_dir()?.join("state.db"))?,
        LocalMode::Memory => SqliteStore::in_memory()?,
    };
    let remote = manifest.state().remote.as_ref();
    let service = remote.map(|remote| HttpStateService::new(remote.url.clone(), tasks.clone()));
    let service = service.transpose()?;
    let (due, dues) = sync_channel(1);
    let ports = Ports {
        host: Arc::new(TauriWindowHost::new(app.handle().clone())),
        ids: random.clone(),
        events: pages.clone(),
        transport: pages,
        clock: Arc::new(SystemClock),
        idp: Arc::new(HttpIdp::new(tasks.clone(), reports.clone())?),
        browser: Arc::new(SystemBrowser::new(tasks, reports)),
        secrets: Arc::new(OsKeyring::new()?),
        presence: Arc::new(OsPresence),
        entropy: random,
        state: Arc::new(state),
        sync: service.map(|service| StateSync {
            service: Arc::new(service),
            due,
        }),
    };
    let runtime = Arc::new(Runtime::new(manifest, modules, ports));
    grant(app, &runtime.access(), &runtime.module_access())?;
    app.manage(Arc::clone(&runtime));
    tray(app, runtime.manifest(), icon)?;
    #[cfg(any(windows, target_os = "linux"))]
    register_link_scheme(app);
    runtime.start();
    let syncing = Arc::clone(&runtime);
    let thread = thread::Builder::new().name("qordia-sync".to_owned());
    thread.spawn(move || syncing.keep_synced(&dues))?;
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

#[cfg(test)]
mod acl_tests;
#[cfg(test)]
mod first_party_tests;
