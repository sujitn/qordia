//! The folders the runtime keeps things in on this computer.

use std::path::PathBuf;

/// The folder of the modules that come with the runtime, among its bundled resources, if it can
/// be found.
pub(crate) fn own_modules<R: tauri::Runtime>(context: &tauri::Context<R>) -> Option<PathBuf> {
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
pub(crate) fn local_folder<R: tauri::Runtime>(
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
