//! Serves each bundle app's folder under its own URI scheme. `qordia_permissions::bundle_file`
//! decides which file a request names; this module resolves links and junctions, checks the
//! real path is still inside the bundle's root, and reads it with the runtime's capped reader.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use qordia_core::Limit;
use qordia_manifest::{App, AppSource};
use qordia_runtime::{ReadError, read_file};
use tauri::http::{HeaderValue, Method, Response, StatusCode, header};
use tauri::{Builder, Runtime};

use crate::{AdapterError, bundle_scheme};

/// Content types by file extension; anything else is `application/octet-stream`.
const TYPES: [(&str, &str); 20] = [
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("json", "application/json"),
    ("map", "application/json"),
    ("webmanifest", "application/manifest+json"),
    ("wasm", "application/wasm"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("ico", "image/x-icon"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain; charset=utf-8"),
];

/// Registers one URI scheme per bundle app, each serving that app's folder.
///
/// # Errors
///
/// [`AdapterError::BundleFolder`] when a bundle folder is missing or unreadable.
pub fn serve_bundles<R: Runtime>(
    mut builder: Builder<R>,
    apps: &[App],
) -> Result<Builder<R>, AdapterError> {
    for app in apps {
        let AppSource::Bundle { root, .. } = &app.source else {
            continue;
        };
        let root = bundle_root(app, root)?;
        builder = builder.register_asynchronous_uri_scheme_protocol(
            bundle_scheme(&app.key),
            move |_context, request, responder| {
                let root = root.clone();
                let (method, path) = (request.method().clone(), request.uri().path().to_owned());
                tauri::async_runtime::spawn_blocking(move || {
                    let response = serve(&root, &method, &path);
                    tracing::debug!(%method, path, status = %response.status(), "bundle request");
                    responder.respond(response);
                });
            },
        );
    }
    Ok(builder)
}

fn bundle_root(app: &App, root: &url::Url) -> Result<PathBuf, AdapterError> {
    let failed = |path: PathBuf, source| AdapterError::BundleFolder {
        app: app.id.clone(),
        path,
        source,
    };
    let path = root.to_file_path().map_err(|()| {
        let source = std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a local path");
        failed(PathBuf::from(root.as_str()), source)
    })?;
    path.canonicalize()
        .map_err(|source| failed(path.clone(), source))
}

/// The response to one request on a bundle origin.
fn serve(root: &Path, method: &Method, path: &str) -> Response<Cow<'static, [u8]>> {
    if method != Method::GET {
        return status(StatusCode::METHOD_NOT_ALLOWED);
    }
    match read(root, path) {
        Ok((body, content_type)) => {
            let mut response = Response::new(Cow::Owned(body));
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(code) => status(code),
    }
}

/// The file a request path names, if it is a regular file inside `root` within the size cap.
fn read(root: &Path, path: &str) -> Result<(Vec<u8>, &'static str), StatusCode> {
    let relative = qordia_permissions::bundle_file(path).map_err(|_| StatusCode::NOT_FOUND)?;
    // Canonical paths resolve symlinks and junctions, so a link cannot lead outside `root`.
    let real = root
        .join(relative)
        .canonicalize()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if !real.starts_with(root) {
        return Err(StatusCode::NOT_FOUND);
    }
    let body = read_file(&real, Limit::BundleFileBytes.max()).map_err(|error| match error {
        ReadError::Io(_) => StatusCode::NOT_FOUND,
        ReadError::TooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
    })?;
    Ok((body, content_type(&real)))
}

fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    TYPES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map_or("application/octet-stream", |(_, content_type)| content_type)
}

fn status(code: StatusCode) -> Response<Cow<'static, [u8]>> {
    let mut response = Response::new(Cow::Borrowed(&[][..]));
    *response.status_mut() = code;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("index.html", "<!doctype html>"),
            ("assets/app.js", "export {}"),
            ("assets/app.css", "body{}"),
            ("data.json", "{}"),
            ("logo.svg", "<svg/>"),
            ("mod.wasm", "\0asm"),
            ("blob.bin", "x"),
        ];
        for (name, body) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        dir
    }

    fn get(root: &Path, path: &str) -> (StatusCode, String) {
        let response = serve(root, &Method::GET, path);
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .map_or("", |v| v.to_str().unwrap())
            .to_owned();
        (response.status(), content_type)
    }

    #[test]
    fn files_are_served_with_their_content_type() {
        let dir = bundle();
        let root = dir.path().canonicalize().unwrap();
        let cases = [
            ("/", "text/html; charset=utf-8"),
            ("/assets/app.js", "text/javascript; charset=utf-8"),
            ("/assets/app.css", "text/css; charset=utf-8"),
            ("/data.json", "application/json"),
            ("/logo.svg", "image/svg+xml"),
            ("/mod.wasm", "application/wasm"),
            ("/blob.bin", "application/octet-stream"),
        ];
        for (path, content_type) in cases {
            assert_eq!(
                get(&root, path),
                (StatusCode::OK, content_type.to_owned()),
                "{path}"
            );
        }
        let response = serve(&root, &Method::GET, "/assets/app.js");
        assert_eq!(response.body().as_ref(), b"export {}");
        assert_eq!(
            response
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
    }

    #[test]
    fn nothing_outside_the_root_or_missing_is_served() {
        let dir = bundle();
        let root = dir.path().join("assets").canonicalize().unwrap();
        for path in [
            "/../index.html",
            "/%2e%2e/index.html",
            "/missing.js",
            "/",
            "/x/",
        ] {
            assert_eq!(get(&root, path).0, StatusCode::NOT_FOUND, "{path}");
        }
        assert_eq!(
            serve(&root, &Method::POST, "/app.js").status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
    }

    #[test]
    fn files_past_the_size_cap_are_refused() {
        let dir = bundle();
        let max = u64::try_from(Limit::BundleFileBytes.max()).unwrap();
        let file = std::fs::File::create(dir.path().join("big.bin")).unwrap();
        file.set_len(max).unwrap();
        let root = dir.path().canonicalize().unwrap();
        assert_eq!(get(&root, "/big.bin").0, StatusCode::OK);
        file.set_len(max + 1).unwrap();
        assert_eq!(get(&root, "/big.bin").0, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn a_link_out_of_the_root_is_not_followed() {
        let dir = bundle();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "secret").unwrap();
        let link = dir.path().join("escape");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(outside.path(), &link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(outside.path(), &link);
        if made.is_err() {
            // Creating symlinks on Windows needs developer mode; the containment check is the
            // same code either way.
            return;
        }
        let root = dir.path().canonicalize().unwrap();
        assert_eq!(get(&root, "/escape/secret.txt").0, StatusCode::NOT_FOUND);
    }
}
