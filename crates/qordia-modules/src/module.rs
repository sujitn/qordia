//! A module's manifest (`qordia-module.json`), parsed and checked.

use std::collections::BTreeSet;

use qordia_manifest::{
    Base, Issue, Issues, ManifestError, Permission, decode, not_blank, window_size,
};
use qordia_types::module_manifest_v1::{self as record, ModuleManifest};
use qordia_windows::{Kind, Size, Style};
use semver::{Version, VersionReq};
use url::Url;

use crate::contributions::{self, Contributions};
use crate::id::ModuleId;

/// The module manifest's schema, which fixes point to.
const SCHEMA: &str = "schemas/module-manifest.v1.json";

/// The name of a module's manifest, at the root of its folder.
pub const MANIFEST_FILE: &str = "qordia-module.json";

/// A checked module manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Its id, unique on the desk.
    pub id: ModuleId,
    /// Its own version.
    pub version: Version,
    /// The runtime versions it works with (`engine`).
    pub engine: VersionReq,
    /// Its name for people.
    pub title: String,
    /// What it does, for people.
    pub description: Option<String>,
    /// The folder of its files, ending in `/`: a `file:` URL, or a network URL.
    pub folder: Url,
    /// Its script, in its folder.
    pub main: Url,
    /// The platform features it asks for. The desk may grant fewer.
    pub permissions: BTreeSet<Permission>,
    /// Its window, when it shows one.
    pub window: Option<Window>,
    /// What it adds to the desk.
    pub contributes: Contributions,
}

/// How a module's window looks. It starts hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Initial size.
    pub size: Size,
    /// Whether people can resize it.
    pub resizable: bool,
    /// Whether it takes the keyboard when people click it.
    pub focusable: bool,
    /// How it looks.
    pub style: Style,
}

/// Parses and checks a module manifest loaded from `location`, the URL of its
/// `qordia-module.json`: a `file:` URL or a network URL.
///
/// # Errors
///
/// [`ManifestError`] listing what is wrong, each with its JSON path and a fix.
pub fn parse(bytes: &[u8], location: &Url) -> Result<Module, ManifestError> {
    let record: ModuleManifest = decode(bytes, SCHEMA)?;
    let base = Base::new(location)?;
    let mut issues = Issues::default();
    let id = ModuleId::parse(&record.id)
        .map_err(|problem| Issue::new("id", problem, "use an id such as `acme.audit-log`"));
    let id = issues.keep(id);
    let version = Version::parse(&record.version).map_err(|error| {
        let problem = format!("`{}` is not a semantic version: {error}", record.version);
        Issue::new("version", problem, "use a version such as `1.0.0`")
    });
    let version = issues.keep(version);
    let engine = VersionReq::parse(&record.engine).map_err(|error| {
        let problem = format!("`{}` is not a range of versions: {error}", record.engine);
        Issue::new("engine", problem, "use a range such as `^0.4.0`")
    });
    let engine = issues.keep(engine);
    not_blank(
        &record.title,
        "title".to_owned(),
        "give the module a title for people",
        &mut issues,
    );
    let main = issues.keep(base.file(&record.main, "main"));
    let window = record.window.as_ref().and_then(|w| window(w, &mut issues));
    let contributes = id
        .as_ref()
        .map(|id| contributions::check(record.contributes.as_ref(), id, &base, &mut issues));
    let module = match (id, version, engine, main, contributes) {
        (Some(id), Some(version), Some(engine), Some(main), Some(contributes)) => Some(Module {
            id,
            version,
            engine,
            title: record.title,
            description: record.description,
            folder: base.folder().clone(),
            main,
            permissions: record.permissions.into_iter().collect(),
            window,
            contributes,
        }),
        _ => None,
    };
    issues.finish(module)
}

fn window(record: &record::ModuleWindow, issues: &mut Issues) -> Option<Window> {
    let size = window_size(Kind::Module, record.width, record.height, "window");
    let size = issues.keep(size)?;
    Some(Window {
        size,
        resizable: record.resizable.unwrap_or(true),
        focusable: record.focusable.unwrap_or(true),
        style: Style {
            frame: record.frame.unwrap_or(Style::NORMAL.frame),
            always_on_top: record.always_on_top.unwrap_or(Style::NORMAL.always_on_top),
            taskbar: record.taskbar.unwrap_or(Style::NORMAL.taskbar),
        },
    })
}
