//! What happened lately on a desk started with `--dev`, for a developer to inspect.

use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::Mutex;

use qordia_core::{InstanceId, Limit, lock};
use qordia_types::desk_snapshot_v1::ActivityEntry;

/// The latest [`Limit::Activity`] things that happened, oldest first. Its lock is a leaf:
/// nothing else is taken while it is held.
#[derive(Debug, Default)]
pub(crate) struct Activity(Mutex<VecDeque<ActivityEntry>>);

impl Activity {
    /// Notes that `what` happened `at`, from or to `instance`, about `detail`, each cut to
    /// [`Limit::ErrorMessageChars`]. The same again only counts on the last entry, so a window
    /// dragged across the screen takes one.
    pub(crate) fn record(&self, at: u64, instance: Option<&InstanceId>, what: &str, detail: &str) {
        let instance_id = instance.map(ToString::to_string);
        let what = Limit::ErrorMessageChars.cut(what);
        let detail = Limit::ErrorMessageChars.cut(detail);
        let mut entries = lock(&self.0);
        if let Some(last) = entries.back_mut()
            && (&last.instance_id, &last.what, &last.detail) == (&instance_id, &what, &detail)
        {
            last.at = at;
            last.count = last.count.saturating_add(1);
            return;
        }
        if entries.len() == Limit::Activity.max() {
            entries.pop_front();
        }
        let count = NonZeroU64::MIN;
        entries.push_back(ActivityEntry {
            at,
            instance_id,
            what,
            detail,
            count,
        });
        debug_assert!(entries.len() <= Limit::Activity.max());
    }

    /// What happened, oldest first.
    pub(crate) fn entries(&self) -> Vec<ActivityEntry> {
        lock(&self.0).iter().cloned().collect()
    }

    /// Forgets what happened.
    pub(crate) fn clear(&self) {
        lock(&self.0).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn it_keeps_the_latest_and_counts_each_run_of_the_same(
            things in proptest::collection::vec(0..3_u8, 0..200),
        ) {
            let activity = Activity::default();
            for (at, thing) in (0_u64..).zip(&things) {
                activity.record(at, None, "t", &thing.to_string());
            }
            let entries = activity.entries();
            let mut runs: Vec<(String, u64)> = Vec::new();
            for thing in &things {
                match runs.last_mut() {
                    Some((last, count)) if *last == thing.to_string() => *count += 1,
                    _ => runs.push((thing.to_string(), 1)),
                }
            }
            let kept = runs.len().min(Limit::Activity.max());
            prop_assert_eq!(entries.len(), kept);
            let seen = entries.iter().map(|e| (e.detail.clone(), e.count.get()));
            prop_assert_eq!(seen.collect::<Vec<_>>(), runs[runs.len() - kept..].to_vec());
            if let Some(last) = entries.last() {
                prop_assert_eq!(last.at, things.len() as u64 - 1);
            }
        }
    }

    #[test]
    fn what_and_detail_are_cut() {
        let activity = Activity::default();
        let long = "x".repeat(Limit::ErrorMessageChars.max() + 1);
        activity.record(0, None, &long, &long);
        let entries = activity.entries();
        assert_eq!(entries[0].what.len(), Limit::ErrorMessageChars.max());
        assert_eq!(entries[0].detail.len(), Limit::ErrorMessageChars.max());
        activity.clear();
        assert_eq!(activity.entries(), []);
    }
}
