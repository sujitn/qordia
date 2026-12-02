//! Which file of a static bundle a request may read. The adapter then resolves links and
//! checks the real path is still inside the bundle's root.

use percent_encoding::percent_decode_str;
use qordia_core::{CoreError, Limit};

/// The file a directory request serves.
const INDEX: &str = "index.html";

/// Why a request path names no file of the bundle.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathRejection {
    /// The path is longer than [`Limit::BundlePathBytes`].
    #[error(transparent)]
    TooLong(#[from] CoreError),
    /// After percent-decoding, the path is not UTF-8.
    #[error("the path is not valid UTF-8")]
    NotUtf8,
    /// A segment is empty, `.` or `..`, or contains `\`, `:` or NUL.
    #[error("the path segment {0:?} is not allowed")]
    Segment(String),
}

/// Maps the path of a request on a bundle origin, such as `/assets/app.js`, to a file path
/// relative to the bundle's root, such as `assets/app.js`. `/` and paths ending in `/`
/// serve `index.html`. The path is decoded once, then every segment must be a plain name.
///
/// # Errors
///
/// [`PathRejection`] for a path that is too long, not UTF-8, or could leave the root.
pub fn bundle_file(request_path: &str) -> Result<String, PathRejection> {
    Limit::BundlePathBytes.check(request_path.len())?;
    let decoded = percent_decode_str(request_path)
        .decode_utf8()
        .map_err(|_| PathRejection::NotUtf8)?;
    let trimmed = decoded.strip_prefix('/').unwrap_or(&decoded);
    let mut file = trimmed.to_owned();
    if file.is_empty() || file.ends_with('/') {
        file.push_str(INDEX);
    }
    let plain =
        |segment: &str| !matches!(segment, "" | "." | "..") && !segment.contains(['\\', ':', '\0']);
    if let Some(bad) = file.split('/').find(|segment| !plain(segment)) {
        return Err(PathRejection::Segment(bad.to_owned()));
    }
    debug_assert!(!file.starts_with('/') && !file.is_empty());
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn plain_paths_map_to_files() {
        let cases = [
            ("/", "index.html"),
            ("", "index.html"),
            ("/index.html", "index.html"),
            ("/assets/app-1a2b.js", "assets/app-1a2b.js"),
            ("/docs/", "docs/index.html"),
            ("/my%20file.json", "my file.json"),
            ("/%252e%252e/x", "%2e%2e/x"),
        ];
        for (path, file) in cases {
            assert_eq!(bundle_file(path).as_deref(), Ok(file), "{path}");
        }
    }

    #[test]
    fn paths_that_could_leave_the_root_are_refused() {
        for path in [
            "/../secret",
            "/a/../../b",
            "/%2e%2e/x",
            "/%2E%2E/x",
            "/./x",
            "//x",
            "/a//b",
            "/..%2fx",
            "/a%5c..%5cb",
            "/a\\b",
            "/C:/x",
            "/x:stream",
            "/x%00.js",
            "/a/%2e",
        ] {
            assert!(
                matches!(bundle_file(path), Err(PathRejection::Segment(_))),
                "{path}"
            );
        }
        assert_eq!(bundle_file("/%ff"), Err(PathRejection::NotUtf8));
    }

    #[test]
    fn the_path_length_is_capped_at_the_boundary() {
        let max = Limit::BundlePathBytes.max();
        assert!(bundle_file(&format!("/{}", "a".repeat(max - 1))).is_ok());
        let error = bundle_file(&format!("/{}", "a".repeat(max)));
        assert!(matches!(error, Err(PathRejection::TooLong(_))));
        assert!(
            error
                .unwrap_err()
                .to_string()
                .starts_with("bundle_path_bytes limit exceeded")
        );
    }

    proptest! {
        /// No accepted path has a segment that could climb out of the root.
        #[test]
        fn accepted_files_are_plain(path in "(/(\\.\\.|\\.|%2[eEfF]|%5[cC]|%00|[a-z]{1,3}|:|\\\\)){0,6}/?") {
            if let Ok(file) = bundle_file(&path) {
                prop_assert!(file.split('/').all(|s| !s.is_empty() && s != "." && s != ".."));
                prop_assert!(!file.contains(['\\', ':', '\0']));
            }
        }
    }
}
