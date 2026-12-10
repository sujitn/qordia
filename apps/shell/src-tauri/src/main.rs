//! The Qordia runtime. A composition root only: it reads machine policy, finds and loads the
//! desk's manifest and modules as policy allows, builds the adapters, injects them into the
//! runtime, and wires the Tauri plugins, the tray and the windows. It holds no logic.
#![forbid(unsafe_code)]
// Release builds are GUI apps on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audit;
mod crashes;
mod desk;
mod diagnostics;
mod folders;
mod logs;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use qordia_adapter_audit::{run_crash_watcher, watch_for_crashes};
use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch, Network};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_policy::{Place, StoredPolicy};
use qordia_adapter_tauri::{
    SystemClock, confirm_link, keep_running_in_tray, plugin, report_failure, serve_bundles,
    serve_modules, with_desk,
};
use qordia_audit::Auditor;
use qordia_auth::desk_of;
use qordia_core::{Clock, Limit, Timestamp};
use qordia_manifest::Manifest;
use qordia_policy::{Policies, PolicyError};
#[cfg(debug_assertions)]
use qordia_policy::{PolicySource, Read};
use qordia_runtime::{
    AUDIT_WAIT, ManifestSource, ModuleFolders, Oversight, admit_runtime, dev_flag, forget_unpinned,
    load_bytes, load_manifest, load_modules, manifest_source, read_policy, sign_in_link,
};
use tauri::image::Image;
use tauri::plugin::TauriPlugin;
use url::Url;

use crate::desk::Desk;
use crate::folders::Kept;

fn main() -> ExitCode {
    run_crash_watcher();
    let context = context();
    let kept = Kept::new(&context);
    // The run's log and audit files are named by when it started.
    let started = SystemClock.now();
    logs::start(&kept, started);
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(done) = diagnostics::when_asked(&kept, &args) {
        return done;
    }
    let done = match sign_in_link(&args) {
        Some(link) => hand_over(context, &link),
        None => start(context, kept, started, &args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            report_failure(&message);
            ExitCode::FAILURE
        }
    }
}

fn start(
    context: tauri::Context<tauri::Wry>,
    kept: Kept,
    started: Timestamp,
    args: &[String],
) -> Result<(), String> {
    // Early, so that a crash from here on leaves a dump.
    let crashes = kept.crashes();
    let _watch = crashes.and_then(|crashes| watch_for_crashes(crashes.folder()));
    let read = read_policy(&stored_policy());
    // Before any flush, as the auditor sends where policy says, over the network policy sets up.
    let network = read.as_ref().map_err(ToString::to_string).and_then(network);
    let secrets = OsKeyring::new().map(Arc::new).map_err(|e| e.to_string());
    let (policies, reach) = (read.as_ref().ok(), network.as_ref().ok());
    let audit = audit::auditor(&kept, started, policies, reach, secrets.as_ref().ok());
    let audit = Arc::new(audit);
    let opened = open(context, args, read, network, kept, secrets, &audit);
    // A desk that runs writes its records as it goes, and the rest as it exits.
    if opened.is_err() {
        audit.flush(AUDIT_WAIT);
    }
    opened
}

/// Opens the desk `args` name, as the machine policy `read` allows, over `network`, with what the
/// runtime `kept` on this computer, and with the keyring `secrets`, with `audit` recording what
/// happens: it runs until the user quits, or hands over to the same desk running already.
fn open(
    context: tauri::Context<tauri::Wry>,
    args: &[String],
    read: Result<Policies, PolicyError>,
    network: Result<Network, String>,
    kept: Kept,
    secrets: Result<Arc<OsKeyring>, String>,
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
    let network = network?;
    let fetch = HttpFetch::new(&network, FETCH_TIMEOUT).map_err(|e| e.to_string())?;
    let loaded = tauri::async_runtime::block_on(load_manifest(&source, oversight, &fetch));
    let manifest = loaded.map_err(|e| e.to_string())?;
    if !confirmed(&source, &manifest) {
        return Ok(());
    }

    let mut context = identify(context, manifest.desk_id());
    context.config_mut().product_name = Some(manifest.platform().name.clone());
    let own = folders::own_modules(&context);
    let pinned = folders::local_folder(&context, "modules", "no pinned module can run");
    let folders = ModuleFolders {
        own: own.as_deref(),
        pinned: pinned.as_deref(),
    };
    let secrets = secrets?;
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
        telemetry: policies.telemetry(),
        kept,
        crash_reports: policies.crash_report_url().cloned(),
    };
    run(context, desk, pinned)
}

/// The network of the computer, with the CAs and client certificates `policies` set.
fn network(policies: &Policies) -> Result<Network, String> {
    let issuers = policies.client_certificate_issuers();
    Network::new(&policies.custom_cas(), &issuers).map_err(|e| e.to_string())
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
            if let Err(error) = desk::setup(app, desk) {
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

/// Hands what the desk is started again with to the desk that runs.
fn single_instance<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri_plugin_single_instance::init(|app, args, _cwd| {
        with_desk(app, move |desk| desk.on_second_start(&args));
    })
}

/// Hands a sign-in link to the desk it is for, which ends this process.
fn hand_over(context: tauri::Context<tauri::Wry>, link: &Url) -> Result<(), String> {
    let desk = desk_of(link).ok_or("the sign-in link names no desk")?;
    let plugin = tauri_plugin_single_instance::init(|_app, _args, _cwd| {});
    let builder = tauri::Builder::default().plugin(plugin);
    let app = builder.build(identify(context, &desk));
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

#[cfg(test)]
mod acl_tests;
#[cfg(test)]
mod first_party_tests;
