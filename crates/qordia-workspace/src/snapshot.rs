//! Workspace snapshots: reading those of every version, and keeping them within
//! [`Limit::DocumentBytes`].

use qordia_core::{Classify, CoreError, ErrorCode, Limit, json_length};
use qordia_types::workspace_v1::{SavedContext, WorkspaceSnapshot};
use serde_json::Value;

use crate::revision::schema_version;
use crate::store::depth;

/// Turns a snapshot of one version into one of the next.
type Migration = fn(Value) -> Result<Value, SnapshotError>;

/// `MIGRATIONS[n]` turns version `n + 1` into `n + 2`. Version 1 is the first.
const MIGRATIONS: &[Migration] = &[];

/// Room in a document for what is around a snapshot: its revision.
const ENVELOPE: usize = 1024;

/// Why a snapshot cannot be restored.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    /// A newer runtime saved it.
    #[error("the workspace was saved by a newer version of Qordia (schema version {0})")]
    Newer(i64),
    /// It is no snapshot.
    #[error("the workspace is damaged: {0}")]
    Malformed(String),
}

impl Classify for SnapshotError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Newer(_) => ErrorCode::Conflict,
            Self::Malformed(_) => ErrorCode::Internal,
        }
    }
}

/// The snapshot in `value`, whichever version saved it.
///
/// # Errors
///
/// [`SnapshotError::Newer`] for a version after this one, and [`SnapshotError::Malformed`] for what
/// is no snapshot.
pub fn open(value: Value) -> Result<WorkspaceSnapshot, SnapshotError> {
    let value = migrate(value, MIGRATIONS)?;
    serde_json::from_value(value).map_err(|error| SnapshotError::Malformed(error.to_string()))
}

fn migrate(mut value: Value, migrations: &[Migration]) -> Result<Value, SnapshotError> {
    let version = schema_version(&value);
    let index = usize::try_from(version.saturating_sub(1));
    let Some(migrations) = index.ok().and_then(|index| migrations.get(index..)) else {
        return Err(match version {
            1.. => SnapshotError::Newer(version),
            _ => SnapshotError::Malformed(format!("its schema version is {version}")),
        });
    };
    for migration in migrations {
        value = migration(value)?;
    }
    Ok(value)
}

/// `snapshot` without contexts that are too deep to read back, and without its oldest ones, as many
/// as it takes to fit in a document.
///
/// # Errors
///
/// [`CoreError::LimitExceeded`] when it does not fit even without contexts.
pub fn fit(mut snapshot: WorkspaceSnapshot) -> Result<WorkspaceSnapshot, CoreError> {
    for channel in &mut snapshot.channels {
        let fits = |value: &Value| depth(value) < Limit::StateDepth.max();
        let contexts = &mut channel.contexts;
        contexts.retain(|saved| {
            saved
                .context
                .values()
                .chain(saved.metadata.values())
                .all(fits)
        });
    }
    let max = Limit::DocumentBytes.max() - ENVELOPE;
    let mut bytes = json_length(&snapshot);
    // Each pass removes one of the contexts, so there are at most as many passes.
    while bytes > max {
        let Some(oldest) = remove_oldest(&mut snapshot) else {
            break;
        };
        bytes -= json_length(&oldest);
    }
    Limit::DocumentBytes.check(bytes + ENVELOPE)?;
    Ok(snapshot)
}

/// Takes out the context that was sent first. A channel has its oldest one last.
fn remove_oldest(snapshot: &mut WorkspaceSnapshot) -> Option<SavedContext> {
    let sent = |context: &SavedContext| {
        let timestamp = context.metadata.get("timestamp");
        timestamp.and_then(Value::as_str).map(str::to_owned)
    };
    let channels = snapshot.channels.iter_mut();
    let channels = channels.filter(|channel| !channel.contexts.is_empty());
    let oldest = channels.min_by_key(|channel| channel.contexts.last().and_then(sent));
    oldest?.contexts.pop()
}

#[cfg(test)]
mod tests {
    use qordia_types::state_v1::StateDocument;
    use qordia_types::workspace_v1::{SavedChannel, SavedWindow};
    use serde_json::{Map, json};

    use super::*;
    use crate::fakes::document;
    use crate::store::{decode, encode};

    fn snapshot(version: i64) -> Value {
        json!({ "schemaVersion": version, "windows": [], "channels": [] })
    }

    #[test]
    fn snapshots_of_this_version_open() {
        let opened = open(snapshot(1)).unwrap();
        assert_eq!(opened.schema_version, 1);
        let newer = open(snapshot(2)).unwrap_err();
        assert_eq!(newer, SnapshotError::Newer(2));
        for value in [json!({}), snapshot(0), json!({ "schemaVersion": 1 })] {
            let error = open(value).unwrap_err();
            assert!(matches!(error, SnapshotError::Malformed(_)), "{error}");
        }
    }

    #[test]
    fn older_snapshots_go_through_every_migration_after_theirs() {
        fn two(value: Value) -> Result<Value, SnapshotError> {
            mark_step(value, "to 2")
        }
        fn three(value: Value) -> Result<Value, SnapshotError> {
            mark_step(value, "to 3")
        }
        fn mark_step(mut value: Value, step: &str) -> Result<Value, SnapshotError> {
            let object = value
                .as_object_mut()
                .ok_or(SnapshotError::Malformed(String::new()))?;
            let steps = object.entry("steps").or_insert(json!([]));
            steps.as_array_mut().unwrap().push(json!(step));
            Ok(value)
        }
        let migrations: [Migration; 2] = [two, three];
        let steps = |version| migrate(snapshot(version), &migrations).map(|v| v["steps"].clone());
        assert_eq!(steps(1), Ok(json!(["to 2", "to 3"])));
        assert_eq!(steps(2), Ok(json!(["to 3"])));
        assert_eq!(steps(3), Ok(Value::Null));
        assert_eq!(steps(4), Err(SnapshotError::Newer(4)));
    }

    #[test]
    #[cfg_attr(miri, ignore = "fills 4 MiB, slow under Miri; the test step runs it")]
    fn the_oldest_contexts_go_when_a_snapshot_is_too_large() {
        let context = |minute: usize, bytes: usize| SavedContext {
            context: json!({ "type": "t", "data": "x".repeat(bytes) })
                .as_object()
                .cloned()
                .unwrap(),
            metadata: json!({ "timestamp": format!("2026-12-04T10:{minute:02}:00.000Z") })
                .as_object()
                .cloned()
                .unwrap(),
        };
        let channel = |id: &str, contexts| SavedChannel {
            id: id.to_owned(),
            contexts,
        };
        let third = Limit::DocumentBytes.max() / 3;
        let channels = vec![
            channel("fdc3.channel.1", vec![context(3, third), context(1, third)]),
            channel("fdc3.channel.2", vec![context(2, third)]),
        ];
        let full = WorkspaceSnapshot {
            schema_version: 1,
            windows: Vec::new(),
            channels,
        };
        let fitted = fit(full).unwrap();
        let left: Vec<usize> = fitted.channels.iter().map(|c| c.contexts.len()).collect();
        assert_eq!(left, [1, 1], "the one from 10:01 went");
        assert!(json_length(&fitted) + ENVELOPE <= Limit::DocumentBytes.max());

        let windows = WorkspaceSnapshot {
            channels: Vec::new(),
            ..fitted
        };
        let state = json!("x".repeat(Limit::DocumentBytes.max()));
        let too_large = WorkspaceSnapshot {
            windows: vec![saved_window(&state)],
            ..windows
        };
        assert!(matches!(
            fit(too_large),
            Err(CoreError::LimitExceeded { .. })
        ));
    }

    #[test]
    fn contexts_too_deep_to_read_back_go() {
        let deep = |levels| (1..levels).fold(json!([1]), |value, _| json!([value]));
        let context = |levels| SavedContext {
            context: Map::from_iter([("data".to_owned(), deep(levels))]),
            metadata: Map::new(),
        };
        let max = Limit::StateDepth.max();
        let mut full = open(snapshot(1)).unwrap();
        full.channels.push(SavedChannel {
            id: "fdc3.channel.1".to_owned(),
            contexts: vec![context(max), context(max - 1)],
        });
        let fitted = fit(full).unwrap();
        assert_eq!(fitted.channels[0].contexts, [context(max - 1)]);
        let value = serde_json::to_value(&fitted).unwrap();
        let document = encode(&StateDocument {
            value,
            ..document(1)
        })
        .unwrap();
        let document = decode(document.as_bytes()).unwrap();
        assert_eq!(open(document.value), Ok(fitted));
    }

    fn saved_window(state: &Value) -> SavedWindow {
        serde_json::from_value(json!({
            "appId": "blotter",
            "instanceId": "1",
            "monitor": { "x": 0, "y": 0, "width": 1920, "height": 1080 },
            "bounds": { "x": 0, "y": 0, "width": 800, "height": 600 },
            "state": state,
        }))
        .unwrap()
    }
}
