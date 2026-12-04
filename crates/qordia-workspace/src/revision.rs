//! The conflict policy: of two edits made apart, the newer wins whole.

use core::cmp::Ordering;

use qordia_core::Timestamp;
use qordia_types::state_v1::{Revision, StateDocument};
use serde_json::Value;

use crate::place::{Kind, SyncedKind};

/// The revision of a save at `now` on the machine `by`. It is newer than the one it `replaces`,
/// even when this machine's clock is behind.
pub(crate) fn next_revision(replaces: Option<&Revision>, now: Timestamp, by: &str) -> Revision {
    let now = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
    let after = replaces.map_or(i64::MIN, |replaced| replaced.at.saturating_add(1));
    Revision {
        at: now.max(after),
        by: by.to_owned(),
    }
}

/// Which of two documents of `kind` is newer. A workspace of a later `schemaVersion` always is, so
/// a desk never replaces one it cannot read.
pub(crate) fn newer(kind: Kind, a: &StateDocument, b: &StateDocument) -> Ordering {
    let version = |document: &StateDocument| match kind {
        Kind::Synced(SyncedKind::Workspace) => schema_version(&document.value),
        _ => 0,
    };
    let order = |d: &StateDocument| (version(d), d.revision.at, d.revision.by.clone());
    order(a).cmp(&order(b))
}

/// The `schemaVersion` of a workspace, or 0 for a value without one.
pub(crate) fn schema_version(value: &Value) -> i64 {
    value
        .get("schemaVersion")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_save_is_newer_than_the_one_it_replaces() {
        let at = |millis| Timestamp::from_millis(millis);
        let first = next_revision(None, at(1000), "b");
        assert_eq!(first.at, 1000);
        // This machine's clock is an hour behind.
        assert_eq!(next_revision(Some(&first), at(0), "a").at, 1001);
        assert_eq!(next_revision(Some(&first), at(5000), "a").at, 5000);
        let last = Revision {
            at: i64::MAX,
            by: "a".to_owned(),
        };
        assert_eq!(next_revision(Some(&last), at(0), "a").at, i64::MAX);
    }

    fn document(at: i64, by: String, version: i64) -> StateDocument {
        StateDocument {
            revision: Revision { at, by },
            value: json!({ "schemaVersion": version }),
        }
    }

    proptest! {
        #[test]
        fn every_desk_picks_the_same_winner(
            a in (0i64..5, "[ab]", 1i64..3), b in (0i64..5, "[ab]", 1i64..3),
        ) {
            let a = document(a.0, a.1, a.2);
            let b = document(b.0, b.1, b.2);
            for kind in SyncedKind::ALL.map(Kind::Synced) {
                prop_assert_eq!(newer(kind, &a, &b), newer(kind, &b, &a).reverse());
            }
            if schema_version(&a.value) > schema_version(&b.value) {
                let workspace = Kind::Synced(SyncedKind::Workspace);
                prop_assert_eq!(newer(workspace, &a, &b), Ordering::Greater);
            }
        }
    }
}
