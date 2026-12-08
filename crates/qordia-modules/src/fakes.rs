//! Module listings for tests in any crate.
//!
//! Enable with `qordia-modules = { workspace = true, features = ["fakes"] }`.

use std::collections::BTreeMap;

use qordia_manifest::{ModuleEntry, ModuleSource};

use crate::{Listed, Module};

/// `module`, listed from the package named as its id, with no ceiling, settings or hotkeys.
#[must_use]
pub fn listed(module: Module) -> Listed {
    let entry = ModuleEntry {
        source: ModuleSource::Package(module.id.to_string()),
        permissions: None,
        settings: serde_json::Map::new(),
        hotkeys: BTreeMap::new(),
    };
    Listed { entry, module }
}
