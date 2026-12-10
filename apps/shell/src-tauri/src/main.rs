//! The Qordia runtime. A composition root only: it reads machine policy, finds and loads the
//! desk's manifest and modules as policy allows, builds the adapters, injects them into the
//! runtime, and wires the Tauri plugins, the tray and the windows. It holds no logic.
#![forbid(unsafe_code)]
// Release builds are GUI apps on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod logs;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::thread;

use qordia_adapter_audit::{AuditFile, origin};
use qordia_adapter_http::{
    FETCH_TIMEOUT, HttpFetch, HttpIdp, HttpStateService, Network, SystemBrowser,
};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_policy::{Place, StoredPolicy};
use qordia_adapter_sqlite::SqliteStore;
use qordia_adapter_tauri::{
    OsNotifier, OsPresence, OsRandom, SystemClock, TauriWindowHost, confirm_link, grant, hotkeys,
    keep_running_in_tray, manage_pages, plugin, report_failure, serve_bundles, serve_modules, tray,
    with_desk,
};
use qordia_audit::{AuditSink, Auditor};
use qordia_auth::desk_of;
use qordia_core::{Clock, Limit};
use qordia_manifest::{LocalMode, Manifest};
use qordia_modules::Registry;
use qordia_policy::{Policies, PolicyError};
#[cfg(debug_assertions)]
use qordia_policy::{PolicySource, Read};
use qordia_runtime::{
    AUDIT_WAIT, ManifestSource, ModuleFolders, Oversight, Ports, Runtime, StateSync, admit_runtime,
    dev_flag, forget_unpinned, load_bytes, load_manifest, load_modules, manifest_source,
    read_policy, sign_in_link,
};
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
    let context = context();
    let read = read_policy(&stored_policy());
    let audit = Arc::new(auditor(&context));
    let opened = open(context, args, read, &audit);
    // A desk that runs writes its records as it goes, and the rest as it exits.
    if opened.is_err() {
        audit.flush(AUDIT_WAIT);
    }
    opened
}

/// Opens the desk `args` name, as the machine policy `read` allows, with `audit` recording what
/// happens: it runs until the user quits, or hands over to the same desk running already.
fn open(
    context: tauri::Context<tauri::Wry>,
    args: &[String],
    read: Result<Policies, PolicyError>,
    audit: &Arc<Auditor>,
) -> Result<(), String> {
    let version = context.package_info().version.clone();
    let policies = admit_runtime(read, &version, audit).map_err(|e| e.to_string())?;
    let oversight = Oversight {
        policies: &policies,
        audit,
    };
    let source = find_manifest(args)?;
    let dev = dev_flag(args, &policies);
    let issuers = policies.client_certificate_issuers();
    let network = Network::new(&policies.custom_cas(), &issuers).map_err(|e| e.to_string())?;
    let fetch = HttpFetch::new(&network, FETCH_TIMEOUT).map_err(|e| e.to_string())?;
    let loaded = tauri::async_runtime::block_on(load_manifest(&source, oversight, &fetch));
    let manifest = loaded.map_err(|e| e.to_string())?;
    if !confirmed(&source, &manifest) {
        return Ok(());
    }

    let mut context = identify(context, manifest.desk_id());
    context.config_mut().product_name = Some(manifest.platform().name.clone());
    let own = own_modules(&context);
    let pinned = local_folder(&context, "modules", "no pinned module can run");
    let folders = ModuleFolders {
        own: own.as_deref(),
        pinned: pinned.as_deref(),
    };
    let secrets = Arc::new(OsKeyring::new().map_err(|e| e.to_string())?);
    // At once, so a slow server holds the desk up for two fetch timeouts at most: the modules'
    // manifests, then their icons. Only a large pinned module, loaded for the first time, takes
    // longer.
    let (icon, (modules, left_out)) = tauri::async_runtime::block_on(futures_util::future::join(
        desk_icon(&manifest, &fetch),
        load_modules(
            &manifest,
            &version,
            &fetch,
            folders,
            dev,
            oversight,
            secrets.as_ref(),
        ),
    ));
    for reason in &left_out {
        tracing::warn!(%reason, "a module is left out");
    }
    if let Some(icon) = &icon {
        context.set_default_window_icon(Some(icon.clone()));
    }
    let desk = Desk {
        manifest,
        modules,
        left_out,
        icon,
        network,
        secrets,
        dev,
        unmanaged: !policies.is_managed(),
        audit: Arc::clone(audit),
    };
    run(context, desk, pinned)
}

/// The auditor of this run. Its file is in the audit folder of the runtime, not of a desk, as
/// policy may refuse a desk before it is known.
fn auditor<R: tauri::Runtime>(context: &tauri::Context<R>) -> Auditor {
    let clock = Arc::new(SystemClock);
    let mut sinks: Vec<Arc<dyn AuditSink>> = Vec::new();
    if let Some(folder) = local_folder(context, "audit", "no audit file is kept") {
        let file = AuditFile::new(folder, clock.now(), std::process::id());
        sinks.push(Arc::new(file));
    }
    let version = context.package_info().version.to_string();
    Auditor::new(origin(&version), clock, sinks)
}

/// Runs `desk` until the user quits, and forgets the modules in `pinned` it no longer pins.
fn run(
    context: tauri::Context<tauri::Wry>,
    desk: Desk,
    pinned: Option<PathBuf>,
) -> Result<(), String> {
    let builder = tauri::Builder::default()
        // First, so starting a desk that already runs hands over before the other plugins start.
        .plugin(single_instance())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(plugin());
    let builder = serve_bundles(builder, desk.manifest.apps()).map_err(|e| e.to_string())?;
    let audit = Arc::clone(&desk.audit);
    let app = serve_modules(builder, desk.modules.modules())
        .map_err(|e| e.to_string())?
        .setup(move |app| {
            // Here, as only the desk that runs gets this far: a second start hands over first.
            if let Some(pinned) = &pinned {
                tauri::async_runtime::spawn_blocking(forget_unpinned(&desk.manifest, pinned));
            }
            // Tauri panics on a setup error, so failures are reported and end the run here.
            if let Err(error) = setup(app, desk) {
                audit.flush(AUDIT_WAIT);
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

/// Where this system keeps policy. In a debug build, on a computer with no policy at all,
/// `QORDIA_TEST_POLICY` may name a JSON file to read as the computer's policy instead, for
/// `pnpm test:network`. Where IT sets policy, it is ignored, so that it cannot loosen IT's.
fn stored_policy() -> StoredPolicy {
    let system = StoredPolicy::of_this_system();
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("QORDIA_TEST_POLICY") {
        if matches!(
            system.read(),
            Ok(Read {
                machine: None,
                user: None
            })
        ) {
            return StoredPolicy::new(Place::Json(PathBuf::from(file)), None);
        }
        tracing::warn!("QORDIA_TEST_POLICY is ignored, as this computer has policy");
    }
    system
}

/// Where the desk's manifest is, from `args`, the current folder and the binary's.
fn find_manifest(args: &[String]) -> Result<ManifestSource, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("cannot read the current folder: {e}"))?;
    let exe = std::env::current_exe().ok();
    let exe_dir = exe
        .as_deref()
        .and_then(|exe| exe.parent())
        .map_or_else(|| cwd.clone(), PathBuf::from);
    manifest_source(args, &cwd, &exe_dir).map_err(|e| e.to_string())
}

/// Whether the desk of `manifest` may start: one from a link only once the user confirms it, as
/// nothing but the manifest and its signature is fetched until then.
fn confirmed(source: &ManifestSource, manifest: &Manifest) -> bool {
    let ManifestSource::Url {
        from_link: true, ..
    } = source
    else {
        return true;
    };
    let origin = manifest.location().origin().ascii_serialization();
    confirm_link(&origin, &manifest.platform().name)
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

/// The folder `name` among the local data of `context`'s identifier, where Tauri keeps the rest,
/// if it can be found. Without it, `lost` is what the runtime goes without.
fn local_folder<R: tauri::Runtime>(
    context: &tauri::Context<R>,
    name: &str,
    lost: &str,
) -> Option<PathBuf> {
    let local = dirs::data_local_dir();
    if local.is_none() {
        tracing::error!("cannot find the folder for local data, so {lost}");
    }
    local.map(|local| local.join(&context.config().identifier).join(name))
}

/// Hands what the desk is started again with to the desk that runs.
fn single_instance<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri_plugin_single_instance::init(|app, args, _cwd| {
        with_desk(app, move |desk| desk.on_second_start(&args));
    })
}

/// Hands a sign-in link to the desk it is for, which ends this process.
fn hand_over(link: &Url) -> Result<(), String> {
    let desk = desk_of(link).ok_or("the sign-in link names no desk")?;
    let plugin = tauri_plugin_single_instance::init(|_app, _args, _cwd| {});
    let builder = tauri::Builder::default().plugin(plugin);
    let app = builder.build(identify(context(), &desk));
    let app = app.map_err(|error| error.to_string())?;
    // The user may start the desk before they have closed the message.
    tauri_plugin_single_instance::destroy(&app);
    Err("the desk you signed in to is not running: start it, and sign in again".to_owned())
}

/// `context` with the identifier of the desk `desk_id`, beneath the runtime's own
/// (docs/adr/0002).
fn identify<R: tauri::Runtime>(mut context: tauri::Context<R>, desk_id: &str) -> tauri::Context<R> {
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

/// A desk with its manifest and modules loaded, ready to start.
struct Desk {
    manifest: Manifest,
    modules: Registry,
    /// The modules left out, to tell the user of.
    left_out: Vec<String>,
    icon: Option<Image<'static>>,
    network: Network,
    /// The keyring, which keeps the user's tokens and the tokens of module registries.
    secrets: Arc<OsKeyring>,
    /// Started by a developer, with dev tools.
    dev: bool,
    /// No policy manages the computer, which the tray says.
    unmanaged: bool,
    /// Records what IT may have to account for.
    audit: Arc<Auditor>,
}

fn setup(app: &mut App, desk: Desk) -> Result<(), Box<dyn Error>> {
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
        secrets: desk.secrets,
        presence: Arc::new(OsPresence),
        entropy: random,
        state: Arc::new(state),
        sync: service.map(|service| StateSync {
            service: Arc::new(service),
            due,
        }),
        audit: desk.audit,
    };
    let runtime = Arc::new(Runtime::new(desk.manifest, desk.modules, ports).with_dev(desk.dev));
    grant(app, &runtime.access(), &runtime.module_access())?;
    app.manage(Arc::clone(&runtime));
    tray(
        app,
        runtime.manifest(),
        &runtime.tray_commands(),
        desk.icon,
        desk.unmanaged,
    )?;
    #[cfg(any(windows, target_os = "linux"))]
    register_link_scheme(app);
    runtime.left_out(&desk.left_out);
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
