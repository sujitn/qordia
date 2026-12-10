//! The architecture as data: which layer each crate is in, what it may depend on, and its
//! coverage floor. Changing this table changes the architecture, so it needs an ADR.

/// Layers from the inside out (docs/adr/0001-architecture.md), and `Sys` beside them: the system
/// calls no safe crate wraps, which only adapters use (docs/adr/0010-native-calls.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Sys,
    Types,
    Core,
    Domain,
    Runtime,
    Adapter,
    Root,
    Tooling,
}

const DOMAIN: [&str; 9] = [
    "qordia-audit",
    "qordia-manifest",
    "qordia-fdc3",
    "qordia-windows",
    "qordia-permissions",
    "qordia-auth",
    "qordia-workspace",
    "qordia-modules",
    "qordia-policy",
];

// Crate families some layers must not reach. A trailing `*` matches a prefix.
const TAURI: &[&str] = &["tauri", "tauri-*", "tao", "wry"];
const ASYNC_RUNTIMES: &[&str] = &["tokio", "async-std", "smol", "mio"];
const IO_LIBS: &[&str] = &["axum", "rusqlite", "r2d2*", "keyring*", "webbrowser"];
/// Clients of databases and cloud stores. The desk never connects to one: it calls a storage
/// service, which holds the credentials (ADR 0008). `rusqlite`, for its own SQLite file, is not
/// among them.
const DATABASE_CLIENTS: &[&str] = &[
    "postgres*",
    "tokio-postgres",
    "sqlx*",
    "diesel*",
    "tiberius",
    "mysql*",
    "mongodb",
    "redis",
    "odbc*",
    "oracle",
    "aws-sdk-*",
    "rust-s3",
    "object_store",
    "azure_*",
    "google-cloud-*",
];

/// HTTP client libraries. Only [`HTTP_CLIENT_HOME`] depends on one, and makes every client with its
/// `Network`, so each follows the computer's proxies and certificates (ADR 0012).
pub(crate) const HTTP_CLIENTS: &[&str] = &[
    "reqwest",
    "ureq",
    "isahc",
    "curl",
    "attohttpc",
    "surf",
    "hyper",
    "hyper-util",
];
pub(crate) const HTTP_CLIENT_HOME: &str = "qordia-adapter-http";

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
        n if n.starts_with("qordia-sys-") => Layer::Sys,
        n if DOMAIN.contains(&n) => Layer::Domain,
        n if n.starts_with("qordia-adapter-") || n.starts_with("qordia-plugin-") => Layer::Adapter,
        _ => return None,
    };
    Some(layer)
}

impl Layer {
    const fn rank(self) -> u8 {
        match self {
            Self::Sys | Self::Types => 0,
            Self::Core => 1,
            Self::Domain => 2,
            Self::Runtime => 3,
            Self::Adapter => 4,
            Self::Root => 5,
            Self::Tooling => 6,
        }
    }

    /// Dependencies point strictly inward. Domain crates may use each other (Cargo
    /// rejects cycles); xtask is outside the graph. Only adapters use a `Sys` crate, which uses
    /// no crate of ours.
    pub(crate) fn may_depend_on(self, inner: Self) -> bool {
        match (self, inner) {
            (Self::Adapter, Self::Sys) | (Self::Domain, Self::Domain) => true,
            (Self::Tooling | Self::Sys, _) | (_, Self::Tooling | Self::Sys) => false,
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

/// Lists of banned crate names.
pub(crate) type Bans = &'static [&'static [&'static str]];

/// External crates `name` must not reach through its normal dependency tree. Pure and `Sys`
/// crates get none of the families, the runtime may use tokio, the state server is headless, and
/// every other composition root is a desk, with no database client.
pub(crate) fn banned_for(name: &str, layer: Layer) -> Bans {
    match layer {
        _ if layer.is_pure() || layer == Layer::Sys => &[
            TAURI,
            ASYNC_RUNTIMES,
            IO_LIBS,
            HTTP_CLIENTS,
            DATABASE_CLIENTS,
        ],
        Layer::Runtime => &[TAURI, IO_LIBS, HTTP_CLIENTS, DATABASE_CLIENTS],
        Layer::Root if name == "qordia-state-server" => &[TAURI],
        Layer::Root => &[DATABASE_CLIENTS],
        _ => &[],
    }
}

pub(crate) fn is_banned(dep: &str, bans: Bans) -> bool {
    bans.iter()
        .flat_map(|family| family.iter())
        .any(|ban| match ban.strip_suffix('*') {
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
        assert_eq!(layer_of("qordia-manifest"), Some(Layer::Domain));
        assert_eq!(layer_of("qordia-adapter-tauri"), Some(Layer::Adapter));
        assert_eq!(layer_of("qordia-plugin-excel"), Some(Layer::Adapter));
        assert_eq!(layer_of("qordia-state-server"), Some(Layer::Root));
        assert_eq!(layer_of("qordia-sys-windows"), Some(Layer::Sys));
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
    fn only_adapters_use_a_sys_crate_which_uses_none_of_ours() {
        use Layer::*;
        assert!(Adapter.may_depend_on(Sys));
        for outer in [Types, Core, Domain, Runtime, Root, Sys] {
            assert!(!outer.may_depend_on(Sys), "{outer:?}");
        }
        assert!(!Sys.may_depend_on(Types));
        assert!(!Sys.may_depend_on(Core));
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
        assert!(is_banned(
            "tauri",
            banned_for("qordia-runtime", Layer::Runtime)
        ));
    }

    #[test]
    fn desks_ban_database_clients_but_not_sqlite() {
        let bans = banned_for("qordia-shell", Layer::Root);
        for dep in [
            "tokio-postgres",
            "postgres-types",
            "tiberius",
            "mongodb",
            "aws-sdk-s3",
        ] {
            assert!(is_banned(dep, bans), "{dep}");
        }
        for dep in ["rusqlite", "reqwest", "aws-lc-rs", "tauri"] {
            assert!(!is_banned(dep, bans), "{dep}");
        }
        let runtime = banned_for("qordia-runtime", Layer::Runtime);
        assert!(is_banned("mongodb", runtime));
        let server = banned_for("qordia-state-server", Layer::Root);
        assert!(!is_banned("tokio-postgres", server));
    }

    #[test]
    fn coverage_floors_apply_to_core_and_domain() {
        assert_eq!(Layer::Core.coverage_floor(), Some(900));
        assert_eq!(Layer::Domain.coverage_floor(), Some(900));
        assert_eq!(Layer::Adapter.coverage_floor(), None);
    }
}
