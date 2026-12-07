//! Qordia's own modules ship with the runtime, and work with its version.

use std::path::Path;

use qordia_manifest::{FIRST_PARTY, INSPECTOR};
use serde_json::Value;
use tauri::test::MockRuntime;
use url::Url;

#[test]
fn each_first_party_module_ships_with_the_runtime_and_works_with_its_version() {
    let context: tauri::Context<MockRuntime> = crate::context();
    let version = &context.package_info().version;
    let shell = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The generated context leaves out what only the bundler reads.
    let config = std::fs::read_to_string(shell.join("tauri.conf.json")).unwrap();
    let config: Value = serde_json::from_str(&config).unwrap();
    let resources = &config["bundle"]["resources"];
    let modules = shell.join("../../../modules").canonicalize().unwrap();
    for package in FIRST_PARTY.into_iter().chain([INSPECTOR]) {
        let name = package.strip_prefix("@qordia/").unwrap();
        let folder = Url::from_directory_path(modules.join(name)).unwrap();
        let manifest = folder.join("qordia-module.json").unwrap();
        let bytes = std::fs::read(manifest.to_file_path().unwrap()).unwrap();
        let module = qordia_modules::parse(&bytes, &manifest).unwrap();
        assert!(
            module.engine.matches(version),
            "{package}: {}",
            module.engine
        );
        let npm = std::fs::read_to_string(modules.join(name).join("package.json")).unwrap();
        let npm: Value = serde_json::from_str(&npm).unwrap();
        assert_eq!(npm["version"], module.version.to_string(), "{package}");
        let main = folder.make_relative(&module.main).unwrap();
        for file in ["qordia-module.json", main.as_str()] {
            let shipped = &resources[format!("../../../modules/{name}/{file}")];
            assert_eq!(
                shipped,
                &format!("modules/{package}/{file}"),
                "{package}: {file}"
            );
        }
    }
}
