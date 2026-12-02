//! The Qordia runtime. A composition root only: it finds and loads the desk's manifest,
//! builds the adapters, injects them into the runtime, and wires the Tauri plugins, the tray
//! and the windows. It holds no logic.
#![forbid(unsafe_code)]
// Release builds are GUI apps on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch};
use qordia_adapter_tauri::{
    LogEvents, OsRandomIds, SystemClock, TauriWindowHost, confirm_link, grant,
    keep_running_in_tray, manage_transport, plugin, report_failure, serve_bundles, show_launcher,
    tray,
};
use qordia_core::Limit;
use qordia_manifest::Manifest;
use qordia_runtime::{ManifestSource, Ports, Runtime, load_bytes, load_manifest, manifest_source};
use tauri::image::Image;
use tauri::{App, Manager};

fn main() -> ExitCode {
    let filter = tracing_subscriber::EnvFilter::try_from_env("QORDIA_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let logging = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
    if let Err(error) = logging {
        eprintln!("qordia: logging is off: {error}");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match start(&args) {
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
    let from_link = matches!(
        source,
        ManifestSource::Url {
            from_link: true,
            ..
        }
    );

    let mut context = context();
    // Each desk gets its own identifier beneath the runtime's (docs/adr/0002).
    let identifier = format!("{}.{}", context.config().identifier, manifest.desk_id());
    context.config_mut().identifier = identifier;
    context.config_mut().product_name = Some(manifest.platform().name.clone());
    let icon = if from_link {
        None
    } else {
        desk_icon(&manifest, &fetch)
    };
    if let Some(icon) = &icon {
        context.set_default_window_icon(Some(icon.clone()));
    }
    let builder = tauri::Builder::default()
        // First, so starting a desk that already runs hands over before anything else.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_launcher(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(plugin());
    let app = serve_bundles(builder, manifest.apps())
        .map_err(|e| e.to_string())?
        .setup(move |app| {
            // Tauri panics on a setup error, so failures are reported and end the run here.
            if let Err(error) = setup(app, manifest, from_link, &fetch, icon) {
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

/// The runtime's Tauri context, expanded once for the whole binary: on macOS it embeds the
/// Info.plist under a fixed symbol, so a second expansion (as in the tests) would not link.
fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// The desk's icon, or `None` to keep the runtime's own when there is none or it is unusable.
fn desk_icon(manifest: &Manifest, fetch: &HttpFetch) -> Option<Image<'static>> {
    let url = manifest.platform().icon.as_ref()?;
    let loaded = tauri::async_runtime::block_on(load_bytes(url, Limit::IconBytes.max(), fetch));
    let bytes = loaded
        .inspect_err(|error| tracing::warn!(%error, "cannot load the desk icon"))
        .ok()?;
    qordia_adapter_tauri::icon(&bytes.body)
}

fn setup(
    app: &mut App,
    manifest: Manifest,
    from_link: bool,
    fetch: &HttpFetch,
    icon: Option<Image<'static>>,
) -> Result<(), Box<dyn Error>> {
    let icon = if from_link {
        let origin = manifest.location().origin().ascii_serialization();
        if !confirm_link(&origin, &manifest.platform().name) {
            app.handle().exit(0);
            return Ok(());
        }
        desk_icon(&manifest, fetch)
    } else {
        icon
    };
    let ports = Ports {
        host: Arc::new(TauriWindowHost::new(app.handle().clone())),
        ids: Arc::new(OsRandomIds::default()),
        events: Arc::new(LogEvents),
        transport: manage_transport(app),
        clock: Arc::new(SystemClock),
    };
    let runtime = Arc::new(Runtime::new(manifest, ports));
    grant(app, &runtime.access())?;
    app.manage(Arc::clone(&runtime));
    tray(app, &runtime.manifest().platform().name, icon)?;
    #[cfg(any(windows, target_os = "linux"))]
    register_link_scheme(app);
    if runtime.manifest().start_workspace().is_none() {
        show_launcher(app.handle());
    }
    for error in runtime.launch_start_workspace() {
        tracing::warn!(%error, "cannot open a start-up app");
    }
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
