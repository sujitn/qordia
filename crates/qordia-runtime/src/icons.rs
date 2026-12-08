//! The icons of modules' dock items, read when the desk loads its modules into `data:` URLs. A
//! module's files are served on its own scheme, whose URLs differ between systems, so a dock in
//! another module's page could not name them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use qordia_core::Limit;
use qordia_modules::{Contributed, Registry, image_type};
use url::Url;

use crate::files::inside;
use crate::load::{Fetch, LoadError, load_bytes};

/// The icons of the dock items of `registry`, all read at once, as `data:` URLs by item id. One
/// that cannot be read, or is larger than [`Limit::DockIconBytes`], is left out, with a warning.
pub(crate) async fn read_icons(registry: &Registry, fetch: &impl Fetch) -> BTreeMap<String, Url> {
    let items = registry
        .dock_items()
        .iter()
        .filter_map(|Contributed { module, item }| {
            let icon = item.icon.as_ref()?;
            // The module manifest takes only icons of a type it knows.
            let media = image_type(icon)?;
            let folder = &registry.module(module)?.module.folder;
            Some(async move { (module, item, media, read(folder, icon, fetch).await) })
        });
    let mut icons = BTreeMap::new();
    for (module, item, media, read) in futures_util::future::join_all(items).await {
        match read {
            Ok(body) => {
                let data = format!("data:{media};base64,{}", STANDARD.encode(body));
                // A base64 `data:` URL always parses.
                if let Ok(data) = Url::parse(&data) {
                    icons.insert(item.id.clone(), data);
                }
            }
            Err(error) => {
                tracing::warn!(%module, item = item.id, %error, "a dock item has no icon");
            }
        }
    }
    icons
}

/// The bytes of the icon at `icon`, of a module in `folder`. A file must be in the folder once
/// links are followed, so that a link cannot show a page a file from elsewhere.
async fn read(folder: &Url, icon: &Url, fetch: &impl Fetch) -> Result<Vec<u8>, LoadError> {
    let at = if icon.scheme() == "file" {
        let path = |url: &Url| {
            url.to_file_path()
                .unwrap_or_else(|()| PathBuf::from(url.path()))
        };
        let failed = |source| LoadError::Read {
            path: path(icon),
            source,
        };
        let root = path(folder).canonicalize().map_err(failed)?;
        let real = inside(&root, &path(icon)).map_err(failed)?;
        // A canonical path is absolute, so it has a URL.
        Url::from_file_path(real).map_err(|()| failed(std::io::Error::other("no file URL")))?
    } else {
        icon.clone()
    };
    Ok(load_bytes(&at, Limit::DockIconBytes.max(), fetch)
        .await?
        .body)
}
