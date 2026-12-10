//! The folders the runtime keeps things in on this computer.

use std::path::PathBuf;

use qordia_adapter_audit::Crashes;

/// What the runtime keeps on this computer beside a desk's data, in the folder of its identifier
/// among the local data: its log, audit and crash dump files, which diagnostics collect.
pub(crate) struct Kept {
    /// The runtime's version.
    pub(crate) version: String,
    /// The folder, if it can be found.
    folder: Option<PathBuf>,
}

impl Kept {
    /// What `context`'s runtime keeps, before it takes a desk's name.
    pub(crate) fn new<R: tauri::Runtime>(context: &tauri::Context<R>) -> Self {
        Self {
            version: context.package_info().version.to_string(),
            folder: local(context),
        }
    }

    /// The folder of the runtime's log files.
    pub(crate) fn logs(&self) -> Option<PathBuf> {
        self.within("logs")
    }

    /// The folder of the runtime's audit files.
    pub(crate) fn audit(&self) -> Option<PathBuf> {
        self.within("audit")
    }

    /// The runtime's crash dumps, in a folder of their own, as the runtime crashes before it
    /// knows its desk too.
    pub(crate) fn crashes(&self) -> Option<Crashes> {
        self.within("crashes").map(Crashes::new)
    }

    fn within(&self, name: &str) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join(name))
    }
}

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
    let local = local(context);
    if local.is_none() {
        tracing::error!("cannot find the folder for local data, so {lost}");
    }
    local.map(|local| local.join(name))
}

/// The folder of `context`'s identifier among the local data, if it can be found.
fn local<R: tauri::Runtime>(context: &tauri::Context<R>) -> Option<PathBuf> {
    dirs::data_local_dir().map(|local| local.join(&context.config().identifier))
}
