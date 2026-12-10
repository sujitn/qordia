//! What every place audit records go to shares: a queue the auditor never waits on, a thread of
//! its own that sends from it in batches, and the tries again.

use core::future::Future;
use core::iter;
use core::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use qordia_audit::{AuditSink, Sealed};
use qordia_core::{Limit, backoff, lock};
use tokio::sync::{mpsc, watch};

/// The wait before a batch is sent again the first time. Each next one is twice as long.
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// The longest wait a place may ask for with `Retry-After`.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// A place audit records go to, a batch at a time.
pub(super) trait Destination: Send + 'static {
    /// Sends `batch` once.
    fn deliver(&mut self, batch: &[Sealed]) -> impl Future<Output = Result<(), Refused>>;

    /// The run has ended, and what it recorded is sent: closes what is open, so that all of it
    /// arrives before the process ends.
    fn close(&mut self) -> impl Future<Output = ()> {
        core::future::ready(())
    }
}

/// Why a batch did not arrive.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// Worth sending again: after `after`, if the place asked for a wait.
    Again {
        reason: String,
        after: Option<Duration>,
    },
    /// Not worth sending again.
    Never(String),
}

impl Refused {
    /// Worth sending again, after the usual wait.
    pub(super) fn again(reason: impl Into<String>) -> Self {
        Self::Again {
            reason: reason.into(),
            after: None,
        }
    }
}

/// A sink whose records a thread of its own sends to one place.
pub(super) struct Queued {
    /// The place, as logs name it: its kind and origin, never a secret.
    name: String,
    /// The queue, until the run ends.
    lines: Mutex<Option<mpsc::Sender<Sealed>>>,
    shared: Arc<Shared>,
}

/// What the auditor's side and the sending thread share.
#[derive(Default)]
struct Shared {
    /// How many records were taken and are neither sent nor dropped, and one more from the end of
    /// the run until the place is closed.
    pending: Mutex<usize>,
    settled: Condvar,
    /// Whether the run is ending, so a batch is sent again with no wait.
    hurry: watch::Sender<bool>,
    dropped: AtomicU64,
}

impl Queued {
    /// A sink for `place`, named `name` in logs, whose records a thread of its own sends.
    pub(super) fn spawn(name: String, place: impl Destination) -> Self {
        let (lines, taken) = mpsc::channel(Limit::QueueDepth.max());
        let shared = Arc::new(Shared::default());
        let (sending, named) = (Arc::clone(&shared), name.clone());
        let thread = std::thread::Builder::new().name("qordia-audit".to_owned());
        let spawned = thread.spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(send_all(taken, &sending, place, &named)),
                Err(error) => tracing::error!(%error, place = named, "cannot send audit records"),
            }
        });
        if let Err(error) = spawned {
            tracing::error!(%error, place = name, "cannot send audit records");
        }
        Self {
            name,
            lines: Mutex::new(Some(lines)),
            shared,
        }
    }
}

impl AuditSink for Queued {
    fn send(&self, sealed: &Sealed) {
        *lock(&self.shared.pending) += 1;
        let refused = match lock(&self.lines).as_ref() {
            Some(lines) => lines
                .try_send(sealed.clone())
                .err()
                .map(|_| "there is no room for it"),
            None => Some("the run has ended"),
        };
        if let Some(reason) = refused {
            self.shared.lost(&self.name, 1, reason);
        }
    }

    fn end(&self) {
        let Some(lines) = lock(&self.lines).take() else {
            return;
        };
        // Before the queue ends, so the sending thread cannot settle the end first.
        *lock(&self.shared.pending) += 1;
        self.shared.hurry.send_replace(true);
        drop(lines);
    }

    fn flush(&self, within: Duration) {
        let pending = lock(&self.shared.pending);
        let waited = self
            .shared
            .settled
            .wait_timeout_while(pending, within, |n| *n > 0);
        let (pending, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if *pending > 0 {
            tracing::warn!(
                place = self.name,
                pending = *pending,
                "audit records not sent in time"
            );
        }
    }
}

impl Shared {
    /// `records` are sent, or dropped.
    fn settle(&self, records: usize) {
        let mut pending = lock(&self.pending);
        *pending = pending.saturating_sub(records);
        self.settled.notify_all();
    }

    /// `records` are dropped for `reason`. The log says so as the count doubles, not each time.
    fn lost(&self, place: &str, records: usize, reason: &str) {
        self.settle(records);
        let records = u64::try_from(records).unwrap_or(u64::MAX);
        let before = self.dropped.fetch_add(records, Ordering::Relaxed);
        let dropped = before.saturating_add(records);
        if before.checked_ilog2() != dropped.checked_ilog2() {
            tracing::warn!(place, reason, dropped, "audit records are dropped");
        }
    }

    /// Waits `wait`, or less once the run is ending.
    async fn pause(&self, wait: Duration) {
        let mut hurry = self.hurry.subscribe();
        let _hurried = tokio::time::timeout(wait, hurry.wait_for(|hurry| *hurry)).await;
    }
}

/// Sends what `taken` gives to `place`, named `name` in logs, in batches, until the run ends. Then
/// it closes the place.
async fn send_all(
    mut taken: mpsc::Receiver<Sealed>,
    shared: &Shared,
    mut place: impl Destination,
    name: &str,
) {
    let mut batch = Vec::new();
    while taken.recv_many(&mut batch, Limit::AuditBatch.max()).await > 0 {
        match send(&mut place, &batch, shared).await {
            Ok(()) => shared.settle(batch.len()),
            Err(reason) => shared.lost(name, batch.len(), &reason),
        }
        batch.clear();
    }
    place.close().await;
    shared.settle(1);
}

/// Sends `batch` until it arrives, `place` refuses it for good, or the tries run out. Then, why.
async fn send(
    place: &mut impl Destination,
    batch: &[Sealed],
    shared: &Shared,
) -> Result<(), String> {
    let waits = iter::once(Duration::ZERO).chain(backoff(FIRST_WAIT, Limit::AuditRetries.max()));
    let (mut reason, mut asked) = (String::new(), None);
    for wait in waits {
        let wait = asked.map_or(wait, |asked: Duration| asked.min(LONGEST_WAIT));
        shared.pause(wait).await;
        match place.deliver(batch).await {
            Ok(()) => return Ok(()),
            Err(Refused::Never(why)) => return Err(why),
            Err(Refused::Again { reason: why, after }) => (reason, asked) = (why, after),
        }
    }
    Err(reason)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use qordia_audit::Event;
    use qordia_audit::fakes::recorded;
    use qordia_core::Timestamp;
    use qordia_core::fakes::FakeClock;

    use super::*;

    /// A place that refuses each batch with the next answer of `answers`, then takes it. It counts
    /// the records of each batch it is given, and a 0 each time it is closed.
    struct Answers {
        answers: Vec<Refused>,
        tries: Arc<Mutex<Vec<usize>>>,
    }

    impl Destination for Answers {
        fn deliver(&mut self, batch: &[Sealed]) -> impl Future<Output = Result<(), Refused>> {
            lock(&self.tries).push(batch.len());
            core::future::ready(if self.answers.is_empty() {
                Ok(())
            } else {
                Err(self.answers.remove(0))
            })
        }

        fn close(&mut self) -> impl Future<Output = ()> {
            lock(&self.tries).push(0);
            core::future::ready(())
        }
    }

    /// `records` sealed lines.
    fn sealed(records: usize) -> Vec<Sealed> {
        let clock = Arc::new(FakeClock::new(Timestamp::from_millis(0)));
        let (auditor, kept) = recorded(clock.clone());
        for made in 0..records {
            if made % Limit::AuditRepeats.max() == 0 {
                clock.advance(Duration::from_secs(60));
            }
            auditor.record(&Event::SignedOut);
        }
        kept.sealed()
    }

    /// Ends the run of `sink`, as the auditor does, and waits for it.
    fn ended(sink: &Queued) {
        sink.end();
        sink.flush(Duration::from_secs(10));
    }

    fn queued(answers: Vec<Refused>) -> (Queued, Arc<Mutex<Vec<usize>>>) {
        let tries = Arc::new(Mutex::new(Vec::new()));
        let place = Answers {
            answers,
            tries: Arc::clone(&tries),
        };
        (Queued::spawn("test".to_owned(), place), tries)
    }

    #[test]
    fn records_go_in_batches_of_at_most_so_many() {
        let (sink, tries) = queued(Vec::new());
        let records = Limit::AuditBatch.max() + 1;
        for sealed in sealed(records) {
            sink.send(&sealed);
        }
        ended(&sink);
        let tries = lock(&tries).clone();
        assert_eq!(tries.iter().sum::<usize>(), records);
        assert!(tries.iter().all(|batch| *batch <= Limit::AuditBatch.max()));
        assert_eq!(tries.last(), Some(&0), "closed once all is sent");
    }

    #[test]
    fn a_batch_is_sent_again_so_many_times_then_dropped() {
        let again = || Refused::again("busy");
        let (sink, tries) = queued((0..=Limit::AuditRetries.max()).map(|_| again()).collect());
        sink.send(&sealed(1)[0]);
        let started = Instant::now();
        ended(&sink);
        let each_try_then_closed = [vec![1; Limit::AuditRetries.max() + 1], vec![0]].concat();
        assert_eq!(*lock(&tries), each_try_then_closed);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the run ending waits for none"
        );
        assert_eq!(sink.shared.dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn what_comes_after_the_end_of_the_run_is_dropped() {
        let (sink, tries) = queued(Vec::new());
        ended(&sink);
        sink.send(&sealed(1)[0]);
        assert_eq!(*lock(&tries), [0]);
        assert_eq!(sink.shared.dropped.load(Ordering::Relaxed), 1);
        assert_eq!(*lock(&sink.shared.pending), 0);
    }

    #[test]
    fn a_batch_refused_for_good_is_not_sent_again() {
        let (sink, tries) = queued(vec![Refused::Never("refused".to_owned())]);
        sink.send(&sealed(1)[0]);
        ended(&sink);
        assert_eq!(*lock(&tries), [1, 0]);
        assert_eq!(sink.shared.dropped.load(Ordering::Relaxed), 1);
    }

    /// A place that takes its first batch only once let go.
    struct Stuck {
        started: std::sync::mpsc::SyncSender<()>,
        let_go: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Destination for Stuck {
        fn deliver(&mut self, _: &[Sealed]) -> impl Future<Output = Result<(), Refused>> {
            let _started = self.started.try_send(());
            let (go, wait) = &*self.let_go;
            drop(wait.wait_while(lock(go), |go| !*go).unwrap());
            core::future::ready(Ok(()))
        }
    }

    #[test]
    fn past_the_queue_records_are_dropped_and_counted() {
        let (started, starts) = std::sync::mpsc::sync_channel(1);
        let let_go = Arc::new((Mutex::new(false), Condvar::new()));
        let place = Stuck {
            started,
            let_go: Arc::clone(&let_go),
        };
        let sink = Queued::spawn("test".to_owned(), place);
        let record = &sealed(1)[0];
        sink.send(record);
        starts.recv().unwrap();
        let room = Limit::QueueDepth.max();
        for _ in 0..room * 2 {
            sink.send(record);
        }
        let dropped = sink.shared.dropped.load(Ordering::Relaxed);
        assert_eq!(dropped, u64::try_from(room).unwrap());
        *lock(&let_go.0) = true;
        let_go.1.notify_all();
        ended(&sink);
        assert_eq!(*lock(&sink.shared.pending), 0);
    }
}
