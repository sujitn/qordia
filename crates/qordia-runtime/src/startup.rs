//! Where the runtime finds its manifest: `--manifest <path|url>`, then a
//! `qordia://launch?manifest=<url>` link, then `qordia.json` next to the binary. Whether it
//! starts for a developer, with `--dev`. And whether it only writes diagnostics, with
//! `--diagnostics <file>`.

use std::path::{Path, PathBuf};

use qordia_manifest::{NetworkRefusal, check_network};
use qordia_policy::Policies;
use url::Url;

/// The manifest file the runtime looks for next to its binary.
const MANIFEST_FILE: &str = "qordia.json";

/// The URL scheme of links to the runtime.
const LINK_SCHEME: &str = "qordia";

const FLAG: &str = "--manifest";

const DEV_FLAG: &str = "--dev";

const DIAGNOSTICS_FLAG: &str = "--diagnostics";

/// Where to load the manifest from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestSource {
    /// A local file.
    File(PathBuf),
    /// A network URL.
    Url {
        /// Where to fetch it.
        url: Url,
        /// It came from a `qordia://` link, which any web page can open, so the user must
        /// confirm it first.
        from_link: bool,
    },
}

/// Why the runtime cannot tell where its manifest is.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartupError {
    /// A flag has no value.
    #[error("`{flag}` needs {needs}")]
    MissingValue {
        /// The flag.
        flag: &'static str,
        /// What its value is.
        needs: &'static str,
    },
    /// A `qordia://` link that is not `qordia://launch?manifest=<url>`.
    #[error("`{link}` is not a launch link: use qordia://launch?manifest=<https URL>")]
    BadLink {
        /// The link as given.
        link: String,
    },
    /// A manifest URL that may not be loaded.
    #[error("{0}: serve the manifest over https")]
    NotAllowed(#[from] NetworkRefusal),
    /// A `file:` URL that names no local path.
    #[error("`{url}` is not a local file path")]
    NotAFile {
        /// The URL as given.
        url: String,
    },
    /// Nothing says where the manifest is.
    #[error(
        "no manifest: pass --manifest <path or URL>, open a qordia://launch?manifest=<URL> link, or put qordia.json in {}",
        dir.display()
    )]
    NoManifest {
        /// The binary's folder, which was searched.
        dir: PathBuf,
    },
}

/// Picks the manifest source from the command line `args` (without the program name).
/// Relative paths resolve against `cwd`; `exe_dir` is searched last.
///
/// # Errors
///
/// [`StartupError`] for a malformed flag or link, or when nothing names a manifest.
pub fn manifest_source(
    args: &[String],
    cwd: &Path,
    exe_dir: &Path,
) -> Result<ManifestSource, StartupError> {
    if let Some(value) = flag_value(args, FLAG, "a path or a URL")? {
        return from_value(value, cwd);
    }
    let link_prefix = format!("{LINK_SCHEME}:");
    if let Some(link) = args.iter().find(|a| a.starts_with(&link_prefix)) {
        return from_link(link);
    }
    let beside = exe_dir.join(MANIFEST_FILE);
    if beside.is_file() {
        return Ok(ManifestSource::File(beside));
    }
    Err(StartupError::NoManifest {
        dir: exe_dir.to_path_buf(),
    })
}

/// Whether `args` start the desk for a developer: with `--dev` as an argument of its own, which
/// no link can pass, when `policies` allow dev tools.
#[must_use]
pub fn dev_flag(args: &[String], policies: &Policies) -> bool {
    policies.dev(args.iter().any(|arg| arg == DEV_FLAG))
}

/// The file that `--diagnostics <file>` in `args` names: the zip of the runtime's diagnostics to
/// write, instead of opening a desk.
///
/// # Errors
///
/// [`StartupError::MissingValue`] when the flag names no file.
pub fn diagnostics_file(args: &[String]) -> Result<Option<PathBuf>, StartupError> {
    let file = flag_value(
        args,
        DIAGNOSTICS_FLAG,
        "the file to write the diagnostics to",
    )?;
    Ok(file.map(PathBuf::from))
}

/// The `qordia://auth` link in `args`, which brings the browser back from a sign-in.
#[must_use]
pub fn sign_in_link(args: &[String]) -> Option<Url> {
    let mut urls = args.iter().filter_map(|arg| Url::parse(arg).ok());
    urls.find(|url| url.scheme() == LINK_SCHEME && url.host_str() == Some("auth"))
}

/// The value of `<flag> <value>` or `<flag>=<value>`, which `needs` describes, if the flag is
/// present.
fn flag_value<'a>(
    args: &'a [String],
    flag: &'static str,
    needs: &'static str,
) -> Result<Option<&'a str>, StartupError> {
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == flag {
            let value = rest.next().filter(|value| !value.starts_with("--"));
            let value = value.ok_or(StartupError::MissingValue { flag, needs })?;
            return Ok(Some(value));
        }
        if let Some(value) = arg.strip_prefix(flag).and_then(|v| v.strip_prefix('=')) {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

/// A URL (`https:`, `http:` or `file:`) or a path relative to `cwd`. A one-letter scheme is
/// a Windows drive, not a URL.
fn from_value(value: &str, cwd: &Path) -> Result<ManifestSource, StartupError> {
    let url = Url::parse(value).ok().filter(|url| url.scheme().len() > 1);
    let Some(url) = url else {
        return Ok(ManifestSource::File(cwd.join(value)));
    };
    if url.scheme() == "file" {
        let path = url.to_file_path().map_err(|()| StartupError::NotAFile {
            url: value.to_owned(),
        })?;
        return Ok(ManifestSource::File(path));
    }
    allowed(url, false)
}

fn allowed(url: Url, from_link: bool) -> Result<ManifestSource, StartupError> {
    check_network(&url)?;
    Ok(ManifestSource::Url { url, from_link })
}

/// Reads the manifest URL out of a `qordia://launch?manifest=<url>` link.
fn from_link(link: &str) -> Result<ManifestSource, StartupError> {
    let bad = || StartupError::BadLink {
        link: link.to_owned(),
    };
    let parsed = Url::parse(link).map_err(|_| bad())?;
    if parsed.host_str() != Some("launch") {
        return Err(bad());
    }
    let (_, target) = parsed
        .query_pairs()
        .find(|(key, _)| key == "manifest")
        .ok_or_else(bad)?;
    let url = Url::parse(&target).map_err(|_| bad())?;
    allowed(url, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(args: &[&str]) -> Result<ManifestSource, StartupError> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let dir = std::env::temp_dir().join("qordia-startup-tests-no-manifest-here");
        manifest_source(&args, Path::new("/work"), &dir)
    }

    fn url(raw: &str, from_link: bool) -> ManifestSource {
        ManifestSource::Url {
            url: Url::parse(raw).unwrap(),
            from_link,
        }
    }

    #[test]
    fn diagnostics_are_written_to_the_file_the_flag_names() {
        let file = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
            diagnostics_file(&args)
        };
        assert_eq!(file(&["--manifest", "q.json"]), Ok(None));
        let named = PathBuf::from("d.zip");
        assert_eq!(file(&["--diagnostics", "d.zip"]), Ok(Some(named.clone())));
        assert_eq!(file(&["--diagnostics=d.zip", "--dev"]), Ok(Some(named)));
        let missing = file(&["--diagnostics", "--manifest", "q.json"]).unwrap_err();
        assert_eq!(
            missing.to_string(),
            "`--diagnostics` needs the file to write the diagnostics to"
        );
    }

    #[test]
    fn the_flag_takes_a_path_or_a_url() {
        let file = ManifestSource::File(Path::new("/work").join("examples/qordia.json"));
        assert_eq!(source(&["--manifest", "examples/qordia.json"]), Ok(file));
        assert_eq!(
            source(&["--manifest=https://desks.acme.example/q.json"]),
            Ok(url("https://desks.acme.example/q.json", false))
        );
        let missing = StartupError::MissingValue {
            flag: FLAG,
            needs: "a path or a URL",
        };
        assert_eq!(source(&["--manifest"]), Err(missing.clone()));
        assert_eq!(source(&["--manifest", "--dev"]), Err(missing.clone()));
        assert_eq!(missing.to_string(), "`--manifest` needs a path or a URL");
        let drive = source(&[r"--manifest=C:\desk\qordia.json"]);
        assert_eq!(
            drive,
            Ok(ManifestSource::File(
                Path::new("/work").join(r"C:\desk\qordia.json")
            ))
        );
    }

    #[test]
    fn file_urls_become_paths_and_remote_http_is_refused() {
        let local = if cfg!(windows) {
            "file:///C:/desk/qordia.json"
        } else {
            "file:///desk/qordia.json"
        };
        let expected = Url::parse(local).unwrap().to_file_path().unwrap();
        assert_eq!(
            source(&["--manifest", local]),
            Ok(ManifestSource::File(expected))
        );
        for refused in [
            "--manifest=http://desks.acme.example/q.json",
            "qordia://launch?manifest=http://desks.acme.example/q.json",
        ] {
            let error = source(&[refused]).unwrap_err();
            assert_eq!(
                error.to_string(),
                "`http://desks.acme.example/q.json` is not https or http on localhost: serve the manifest over https"
            );
        }
        assert_eq!(
            source(&["--manifest=http://localhost:8080/q.json"]),
            Ok(url("http://localhost:8080/q.json", false))
        );
    }

    #[test]
    fn the_flag_wins_over_a_link() {
        let args = [
            "qordia://launch?manifest=https://a.example/q.json",
            "--manifest",
            "https://b.example/q.json",
        ];
        assert_eq!(source(&args), Ok(url("https://b.example/q.json", false)));
    }

    #[test]
    fn launch_links_carry_the_manifest_url() {
        let link = "qordia://launch?manifest=https%3A%2F%2Fdesks.acme.example%2Fq.json";
        assert_eq!(
            source(&[link]),
            Ok(url("https://desks.acme.example/q.json", true))
        );
        for bad in [
            "qordia://open?manifest=https://a.example",
            "qordia://launch?x=1",
            "qordia://launch?manifest=nope",
            "qordia:",
        ] {
            assert!(
                matches!(source(&[bad]), Err(StartupError::BadLink { .. })),
                "{bad}"
            );
        }
    }

    #[test]
    fn without_flag_or_link_the_binary_folder_is_searched() {
        let error = source(&["--other"]).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("no manifest: pass --manifest")
        );
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let found = manifest_source(&[], Path::new("/work"), &dir);
        assert_eq!(found, Ok(ManifestSource::File(dir.join(MANIFEST_FILE))));
    }

    #[test]
    fn a_sign_in_link_is_told_from_a_launch_link() {
        let link = |arg: &str| sign_in_link(&["qordia.exe".to_owned(), arg.to_owned()]);
        for back in [
            "qordia://auth?code=c&state=s",
            "qordia://auth/?code=c&state=s",
        ] {
            assert_eq!(link(back), Url::parse(back).ok());
        }
        for other in ["qordia://launch?manifest=x", "https://auth/?code=c"] {
            assert_eq!(link(other), None);
        }
    }

    fn policies(machine: Option<serde_json::Value>) -> Policies {
        let read = qordia_policy::Read {
            machine,
            user: None,
        };
        Policies::parse(&read).unwrap()
    }

    #[test]
    fn only_an_argument_of_its_own_starts_a_desk_for_a_developer() {
        let unmanaged = policies(None);
        let dev = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
            dev_flag(&args, &unmanaged)
        };
        assert!(dev(&["--manifest", "qordia.json", "--dev"]));
        assert!(!dev(&["--manifest", "qordia.json"]));
        assert!(!dev(&[
            "qordia://launch?manifest=https://acme.example/q.json&--dev"
        ]));
        assert!(!dev(&["--dev=true"]));
    }

    #[test]
    fn policy_can_turn_dev_tools_off() {
        let off = policies(Some(serde_json::json!({"DevToolsEnabled": false})));
        assert!(!dev_flag(&["--dev".to_owned()], &off));
    }
}
