//! The modules a desk lists.

use std::collections::BTreeSet;

use qordia_manifest::{FIRST_PARTY, ModuleSource, parse};
use url::Url;

use crate::support::{BLOTTER, issues, local, manifest};

#[test]
fn a_desk_without_a_module_list_gets_qordias_own_and_an_empty_one_none() {
    let none = parse(manifest("", "", "").as_bytes(), &local()).unwrap();
    let sources = none.modules().iter().map(|m| m.source.clone());
    let own = FIRST_PARTY.map(|name| ModuleSource::Package(name.to_owned()));
    assert_eq!(sources.collect::<Vec<_>>(), own);
    assert!(none.modules().iter().all(|m| m.permissions.is_none()));
    let empty = parse(manifest("", "", r#", "modules": []"#).as_bytes(), &local()).unwrap();
    assert_eq!(empty.modules(), &[]);
}

#[test]
fn modules_keep_their_ceiling_settings_and_keys() {
    let top = r#", "modules": [
        {"source": "@qordia/launcher", "hotkeys": {"qordia.launcher.show": "Ctrl+Alt+Space"}},
        {"source": "./modules/audit", "settings": {"level": "all"}},
        {"source": "https://modules.acme.example/news", "permissions": []},
        {"source": "http://localhost:5173/"}
    ]"#;
    let parsed = parse(manifest("", "", top).as_bytes(), &local()).unwrap();
    let modules = parsed.modules();
    assert_eq!(
        modules[0].source,
        ModuleSource::Package("@qordia/launcher".to_owned())
    );
    assert_eq!(
        modules[0].hotkeys["qordia.launcher.show"].to_string(),
        "Ctrl+Alt+Space"
    );
    assert_eq!(modules[0].permissions, None);
    let audit = Url::parse("file:///C:/desk/modules/audit/").unwrap();
    assert_eq!(modules[1].source, ModuleSource::Folder(audit));
    assert_eq!(modules[1].settings["level"], "all");
    assert_eq!(modules[2].permissions, Some(BTreeSet::new()));
    assert!(
        matches!(&modules[3].source, ModuleSource::Remote(url) if url.as_str() == "http://localhost:5173/")
    );
}

#[test]
fn module_lists_are_checked() {
    let top = r#", "modules": [
        {"source": "https://modules.acme.example/news"},
        {"source": "@qordia/dock"},
        {"source": "@qordia/dock"},
        {"source": "Not A Package"},
        {"source": "@qordia/launcher", "hotkeys": {"qordia.launcher.show": "Hyper+K"}}
    ]"#;
    let app = BLOTTER.replace(
        r#""type""#,
        r#""permissions": ["apps.launch", "desk.inspect", "screen.reserve"], "type""#,
    );
    let found = issues(&manifest(&app, "", top));
    let paths: Vec<&str> = found.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "apps[0].permissions[1]",
            "apps[0].permissions[2]",
            "modules[0].permissions",
            "modules[2].source",
            "modules[3].source",
            "modules[4].hotkeys[\"qordia.launcher.show\"]"
        ]
    );
    assert_eq!(found[0].problem, "`desk.inspect` is for modules only");
    assert_eq!(found[1].problem, "`screen.reserve` is for modules only");
    assert!(found[2].fix.contains("`[]` for nothing"), "{}", found[2]);
    assert_eq!(found[3].problem, "`@qordia/dock` is already listed");
    assert_eq!(found[5].problem, "`Hyper` is not a modifier");
}
