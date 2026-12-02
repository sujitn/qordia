//! The architecture as data: which layer each crate is in, what it may depend on, and its
//! coverage floor. Changing this table changes the architecture, so it needs an ADR.

/// Layers from the inside out (docs/adr/0001-architecture.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Types,
    Core,
    Domain,
    Runtime,
    Adapter,
    Root,
    Tooling,
}

const DOMAIN: [&str; 6] = [
    "qordia-fdc3",
    "qordia-windows",
    "qordia-permissions",
    "qordia-auth",
    "qordia-workspace",
    "qordia-modules",
];

/// Crates that would give pure code Tauri, I/O or an async runtime. A trailing `*` matches
/// a prefix.
const PURE_BANS: &[&str] = &[
    "tauri",
    "tauri-*",
    "tao",
    "wry",
    "tokio",
    "async-std",
    "smol",
    "mio",
    "reqwest",
    "hyper",
    "axum",
    "rusqlite",
    "sqlx",
    "keyring",
    "openidconnect",
];

/// The runtime may use tokio, but never Tauri or a concrete I/O library.
const RUNTIME_BANS: &[&str] = &[
    "tauri",
    "tauri-*",
    "tao",
    "wry",
    "reqwest",
    "hyper",
    "axum",
    "rusqlite",
    "sqlx",
    "keyring",
    "openidconnect",
];

/// The state server is a headless service.
const SERVER_BANS: &[&str] = &["tauri", "tauri-*", "tao", "wry"];

/// npm packages allowed to depend on `@tauri-apps/*`.
pub(crate) const TAURI_JS_ALLOWED: [&str; 2] = ["@qordia/protocol", "@qordia/shell"];

/// The layer of a workspace crate, or `None` for a crate missing from the table.
pub(crate) fn layer_of(name: &str) -> Option<Layer> {
    let layer = match name {
        "qordia-types" => Layer::Types,
        "qordia-core" => Layer::Core,
        "qordia-runtime" => Layer::Runtime,
        "qordia-shell" | "qordia-state-server" => Layer::Root,
        "xtask" => Layer::Tooling,
        n if DOMAIN.contains(&n) => Layer::Domain,
        n if n.starts_with("qordia-adapter-") || n.starts_with("qordia-plugin-") => Layer::Adapter,
        _ => return None,
    };
    Some(layer)
}

impl Layer {
    const fn rank(self) -> u8 {
        match self {
            Self::Types => 0,
            Self::Core => 1,
            Self::Domain => 2,
            Self::Runtime => 3,
            Self::Adapter => 4,
            Self::Root => 5,
            Self::Tooling => 6,
        }
    }

    /// Dependencies point strictly inward. Domain crates may use each other (Cargo
    /// rejects cycles); xtask is outside the graph.
    pub(crate) fn may_depend_on(self, inner: Self) -> bool {
        match (self, inner) {
            (Self::Tooling, _) | (_, Self::Tooling) => false,
            (Self::Domain, Self::Domain) => true,
            _ => inner.rank() < self.rank(),
        }
    }

    /// Types, core and domain crates: no Tauri, no I/O, no async runtime.
    pub(crate) const fn is_pure(self) -> bool {
        matches!(self, Self::Types | Self::Core | Self::Domain)
    }

    /// Minimum line coverage in permille, for crates that have one.
    pub(crate) const fn coverage_floor(self) -> Option<u64> {
        match self {
            Self::Core | Self::Domain => Some(900),
            _ => None,
        }
    }
}

/// External crates `name` must not reach through its normal dependency tree.
pub(crate) fn banned_for(name: &str, layer: Layer) -> &'static [&'static str] {
    match layer {
        _ if layer.is_pure() => PURE_BANS,
        Layer::Runtime => RUNTIME_BANS,
        Layer::Root if name == "qordia-state-server" => SERVER_BANS,
        _ => &[],
    }
}

pub(crate) fn is_banned(dep: &str, bans: &[&str]) -> bool {
    bans.iter().any(|ban| match ban.strip_suffix('*') {
        Some(prefix) => dep.starts_with(prefix),
        None => dep == *ban,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_planned_crate_has_a_layer() {
        assert_eq!(layer_of("qordia-fdc3"), Some(Layer::Domain));
        assert_eq!(layer_of("qordia-adapter-tauri"), Some(Layer::Adapter));
        assert_eq!(layer_of("qordia-plugin-excel"), Some(Layer::Adapter));
        assert_eq!(layer_of("qordia-state-server"), Some(Layer::Root));
        assert_eq!(layer_of("qordia-utils"), None);
    }

    #[test]
    fn dependencies_point_inward_only() {
        use Layer::*;
        assert!(Domain.may_depend_on(Core));
        assert!(Domain.may_depend_on(Domain));
        assert!(Core.may_depend_on(Types));
        assert!(Root.may_depend_on(Adapter));
        assert!(!Domain.may_depend_on(Adapter));
        assert!(!Domain.may_depend_on(Runtime));
        assert!(!Core.may_depend_on(Domain));
        assert!(!Adapter.may_depend_on(Adapter));
        assert!(!Root.may_depend_on(Root));
        assert!(!Root.may_depend_on(Tooling));
        assert!(!Tooling.may_depend_on(Core));
    }

    #[test]
    fn pure_crates_cannot_reach_tauri_or_tokio() {
        let bans = banned_for("qordia-fdc3", Layer::Domain);
        for dep in ["tauri", "tauri-utils", "tokio", "wry", "rusqlite"] {
            assert!(is_banned(dep, bans), "{dep}");
        }
        for dep in ["serde", "thiserror", "taurine", "tokio-util-free"] {
            assert!(!is_banned(dep, bans), "{dep}");
        }
        assert!(!is_banned(
            "tokio",
            banned_for("qordia-runtime", Layer::Runtime)
        ));
        assert!(is_banned(
            "tauri",
            banned_for("qordia-state-server", Layer::Root)
        ));
        assert_eq!(banned_for("qordia-shell", Layer::Root), &[] as &[&str]);
    }

    #[test]
    fn coverage_floors_apply_to_core_and_domain() {
        assert_eq!(Layer::Core.coverage_floor(), Some(900));
        assert_eq!(Layer::Domain.coverage_floor(), Some(900));
        assert_eq!(Layer::Adapter.coverage_floor(), None);
    }
}
