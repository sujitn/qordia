//! Whether the files in `schemas/ipc/fdc3/` are still the ones FINOS published.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::DIR;
use crate::failure::Result;
use crate::repo;

/// Where `pnpm install` puts the published files the copies must equal.
const PUBLISHED: [(&str, &str); 2] = [
    (
        "api",
        "packages/sdk-fdc3/node_modules/@finos/fdc3-schema/dist/schemas/api",
    ),
    (
        "context",
        "packages/sdk-fdc3/node_modules/@finos/fdc3-context/dist/schemas/context",
    ),
];

/// Violations when a copy among `files` (repo-relative paths) differs from its checksum or from
/// the published file, or has none.
pub(crate) fn drift(root: &Path, files: &[String]) -> Result<Vec<String>> {
    let mut violations = Vec::new();
    let mut sums = BTreeSet::new();
    for (folder, published) in PUBLISHED {
        let prefix = format!("{DIR}/{folder}/");
        for (path, name) in files
            .iter()
            .filter_map(|f| Some((f, f.strip_prefix(&prefix)?)))
        {
            let copy = repo::read(root, path)?;
            sums.insert(checksum(&format!("{folder}/{name}"), &copy));
            let original = format!("{published}/{name}");
            match fs::read_to_string(root.join(&original)) {
                Ok(text) if text == copy => {}
                Ok(_) => violations.push(format!("{path} differs from {original}")),
                Err(_) => violations.push(format!(
                    "{path} has no published original {original}; run `pnpm install`"
                )),
            }
        }
    }
    let listed = repo::read(root, &format!("{DIR}/SHA256SUMS"))?;
    violations.extend(unlisted(&sums, &listed));
    Ok(violations)
}

/// The line of `SHA256SUMS` for a file, as `sha256sum --text` writes it.
fn checksum(name: &str, text: &str) -> String {
    let digest = Sha256::digest(text);
    let hex: Vec<String> = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}  {name}", hex.concat())
}

/// Violations for the lines only one of `sums` and `listed`, the text of `SHA256SUMS`, has.
fn unlisted(sums: &BTreeSet<String>, listed: &str) -> Vec<String> {
    let listed = listed.lines().map(str::to_owned).collect();
    let differ = sums.symmetric_difference(&listed);
    let names: BTreeSet<&str> = differ
        .map(|line| line.rsplit(' ').next().unwrap_or_default())
        .collect();
    let violation = |name| format!("{DIR}/{name} does not match its line in SHA256SUMS");
    names.into_iter().map(violation).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_must_match_its_checksum() {
        // `printf abc | sha256sum --text`, the test vector of FIPS 180-4.
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  api/a";
        assert_eq!(checksum("api/a", "abc"), abc);
        let sums = BTreeSet::from([abc.to_owned()]);
        let unedited = unlisted(&sums, &format!("{abc}\n"));
        assert_eq!(unedited, Vec::<String>::new());
        let edited = unlisted(&sums, &format!("{}\n", checksum("api/a", "abd")));
        assert_eq!(edited.len(), 1, "{edited:?}");
        assert_eq!(unlisted(&sums, "").len(), 1, "a new file");
        let gone = unlisted(&BTreeSet::new(), &format!("{abc}\n"));
        assert_eq!(gone.len(), 1, "a missing file");
    }
}
