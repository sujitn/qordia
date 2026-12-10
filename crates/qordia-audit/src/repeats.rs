//! Holds back repeats. Of the same records, of one type about one app or module and, for a refused
//! call, the same call, at most [`Limit::AuditRepeats`] in a minute go out as they happen, and one
//! record when the minute is over counts the rest, so that a page that keeps calling cannot flood
//! the log. A different call is never held back behind them. Past [`Limit::AuditSubjects`], records
//! about yet more subjects are counted together, by type, so that new names do not get round it.

use core::num::NonZeroU64;
use core::time::Duration;

use qordia_core::{Limit, Timestamp};
use qordia_types::audit_event_v1::{AuditRecord, AuditType};

const MINUTE: Duration = Duration::from_secs(60);

/// The same records in the minute from the first of them.
#[derive(Debug)]
struct Minute {
    kind: AuditType,
    /// What makes them the same: the app or module, and the call refused.
    same: (String, String),
    ends: Timestamp,
    sent: usize,
    /// The last record held back, and how many were.
    held: Option<(AuditRecord, NonZeroU64)>,
}

#[derive(Debug, Default)]
pub(crate) struct Repeats {
    minutes: Vec<Minute>,
}

impl Repeats {
    /// `record`, which `same` tells apart from others of its type, if it goes out at `now`;
    /// otherwise it is held back and counted.
    pub(crate) fn admit(
        &mut self,
        now: Timestamp,
        (who, what): (&str, &str),
        record: AuditRecord,
    ) -> Option<AuditRecord> {
        let kind = record.type_;
        let tracked = |minutes: &[Minute], (who, what): (&str, &str)| {
            (minutes.iter()).position(|m| m.kind == kind && m.same.0 == who && m.same.1 == what)
        };
        let mut same = (who, what);
        let mut at = tracked(&self.minutes, same);
        if at.is_none() && self.minutes.len() >= Limit::AuditSubjects.max() {
            same = ("", "");
            at = tracked(&self.minutes, same);
        }
        let Some(minute) = at.and_then(|at| self.minutes.get_mut(at)) else {
            // At most one more than the limit for each type.
            self.minutes.push(Minute {
                kind,
                same: (same.0.to_owned(), same.1.to_owned()),
                ends: now.saturating_add(MINUTE),
                sent: 1,
                held: None,
            });
            return Some(record);
        };
        if minute.sent < Limit::AuditRepeats.max() {
            minute.sent += 1;
            return Some(record);
        }
        let count = minute
            .held
            .take()
            .map_or(NonZeroU64::MIN, |(_, count)| count.saturating_add(1));
        minute.held = Some((record, count));
        None
    }

    /// The records that count what was held back in the minutes over at `now`, which end.
    pub(crate) fn due(&mut self, now: Timestamp) -> Vec<AuditRecord> {
        let mut due = Vec::new();
        self.minutes.retain_mut(|minute| {
            if minute.ends > now {
                return true;
            }
            if let Some((mut record, count)) = minute.held.take() {
                record.count = Some(count);
                due.push(record);
            }
            false
        });
        due
    }

    /// The records that count what was held back, in every minute, which all end.
    pub(crate) fn all(&mut self) -> Vec<AuditRecord> {
        self.due(Timestamp::from_millis(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::record_at;

    const LIMIT: usize = 10;

    fn admit_many(repeats: &mut Repeats, subject: &str, times: usize) -> usize {
        (0..times)
            .filter_map(|i| {
                let millis = u64::try_from(i).unwrap();
                let at = Timestamp::from_millis(millis);
                repeats.admit(at, (subject, ""), record_at(millis))
            })
            .count()
    }

    #[test]
    fn past_the_limit_in_a_minute_one_record_counts_the_rest() {
        assert_eq!(Limit::AuditRepeats.max(), LIMIT);
        let mut repeats = Repeats::default();
        assert_eq!(admit_many(&mut repeats, "blotter", LIMIT + 5), LIMIT);
        assert_eq!(repeats.due(Timestamp::from_millis(59_999)), vec![]);
        let due = repeats.due(Timestamp::from_millis(60_000));
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].count, NonZeroU64::new(5));
        assert_eq!(due[0], {
            let mut last = record_at(14);
            last.count = NonZeroU64::new(5);
            last
        });
        // A new minute starts with the next record.
        assert_eq!(admit_many(&mut repeats, "blotter", 1), 1);
    }

    #[test]
    fn at_the_limit_nothing_is_held_back() {
        let mut repeats = Repeats::default();
        assert_eq!(admit_many(&mut repeats, "blotter", LIMIT), LIMIT);
        assert_eq!(repeats.all(), vec![]);
    }

    #[test]
    fn each_subject_is_counted_apart() {
        let mut repeats = Repeats::default();
        assert_eq!(admit_many(&mut repeats, "blotter", LIMIT + 1), LIMIT);
        assert_eq!(admit_many(&mut repeats, "chart", LIMIT), LIMIT);
        assert_eq!(repeats.all().len(), 1);
    }

    #[test]
    fn past_the_subjects_it_counts_new_ones_together() {
        let mut repeats = Repeats::default();
        let max = Limit::AuditSubjects.max();
        for subject in 0..max {
            admit_many(&mut repeats, &subject.to_string(), 1);
        }
        let new = (0..LIMIT + 3).map(|i| format!("new {i}"));
        let admitted = new.filter(|subject| {
            let record = record_at(0);
            repeats
                .admit(Timestamp::from_millis(0), (subject, ""), record)
                .is_some()
        });
        assert_eq!(admitted.count(), LIMIT);
        assert_eq!(repeats.minutes.len(), max + 1);
        let counted = repeats.all();
        assert_eq!(counted.len(), 1);
        assert_eq!(counted[0].count, NonZeroU64::new(3));
    }
}
