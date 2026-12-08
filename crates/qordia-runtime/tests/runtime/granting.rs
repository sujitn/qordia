//! What a module learns of the permissions the desk granted it.

use std::collections::BTreeSet;
use std::sync::Arc;

use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_permissions::Command;
use qordia_runtime::{Caller, load_manifest};
use qordia_types::manifest_v1::Permission;
use semver::Version;
use serde_json::json;
use url::Url;

use crate::modules::module_window;
use crate::support::{desk_with, fixture, no_fetch, now};

#[test]
fn a_module_learns_what_it_asked_for_less_what_the_desk_withheld() {
    let module = json!({"id": "acme.audit", "version": "1.0.0", "engine": "*", "title": "Audit",
        "main": "index.js", "permissions": ["apps.launch", "windows.manage"]});
    let at = Url::parse("file:///desk/modules/acme.audit/qordia-module.json").unwrap();
    let mut audit = listed(qordia_modules::parse(module.to_string().as_bytes(), &at).unwrap());
    let ceiling = [Permission::AppsLaunch, Permission::AuthSignOut];
    audit.entry.permissions = Some(BTreeSet::from(ceiling));
    let (registry, problems) = Registry::build(vec![audit], &[], &Version::new(0, 1, 0));
    assert!(problems.is_empty(), "{problems:?}");
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch())).unwrap();
    let desk = desk_with(manifest, registry, Arc::default(), None);
    desk.runtime.start();

    let me = Caller::Module(module_window(&desk).instance);
    let described = desk.call_as(&me, Command::CurrentModule, &json!({})).ok();
    assert_eq!(described["permissions"], json!(["apps.launch"]));
}
