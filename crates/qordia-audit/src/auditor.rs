//! The auditor of a run: it makes each event's record, seals it into the run's chain, and gives
//! the line to every sink.

use core::time::Duration;
use std::sync::{Arc, Mutex};

use qordia_core::{Clock, Limit, lock};
use qordia_types::audit_event_v1::{AuditDesk, AuditRecord};

use crate::chain::{Chain, Sealed};
use crate::event::Event;
use crate::record::{Context, Identity, Origin, record};
use crate::repeats::Repeats;

/// Where audit lines go: a file, a syslog server, a collector. Port.
pub trait AuditSink: Send + Sync {
    /// Takes the next line of the chain. It returns at once, and does not call the auditor: the
    /// auditor's lock is held, so that every sink gets the lines in the order of the chain. A sink
    /// that cannot keep up drops what it has no room for, and says so in its log.
    fn send(&self, sealed: &Sealed);

    /// The run is ending: it sends what it took without waiting for later tries, and then closes
    /// what it has open. It returns at once, so that every sink is at it before the auditor waits
    /// for any.
    fn end(&self) {}

    /// Waits until what it took is written or sent, for at most `within`.
    fn flush(&self, within: Duration);
}

/// Records what happens in one run of a desk's runtime.
pub struct Auditor {
    origin: Origin,
    clock: Arc<dyn Clock>,
    sinks: Vec<Arc<dyn AuditSink>>,
    /// A leaf: nothing else is locked while it is held.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    context: Context,
    chain: Chain,
    repeats: Repeats,
    /// Whether the run has begun, so records go to the sinks as they are made.
    begun: bool,
    /// Records made before then, not yet sealed.
    held: Vec<AuditRecord>,
}

impl Auditor {
    /// An auditor whose records `origin` makes and `sinks` carry. It holds them until the run
    /// [begins](Self::begin) or is [flushed](Self::flush): a desk started again hands over to the
    /// one that runs, and what it recorded would describe a run that never was.
    #[must_use]
    pub fn new(origin: Origin, clock: Arc<dyn Clock>, sinks: Vec<Arc<dyn AuditSink>>) -> Self {
        Self {
            origin,
            clock,
            sinks,
            state: Mutex::default(),
        }
    }

    /// Who and where its records come from.
    #[must_use]
    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The run has begun: it is the desk that runs. What was recorded until now goes to the sinks,
    /// and the rest as it is recorded.
    pub fn begin(&self) {
        let mut state = lock(&self.state);
        state.begun = true;
        self.send(&mut state, []);
    }

    /// Names the desk in the records from now on.
    pub fn set_desk(&self, desk: AuditDesk) {
        lock(&self.state).context.desk = Some(desk);
    }

    /// Names who signed in, if anyone, in the records from now on.
    pub fn set_user(&self, user: Option<Identity>) {
        lock(&self.state).context.user = user;
    }

    /// Records `event`, unless it repeats too often: then a record at the end of the minute
    /// counts it.
    pub fn record(&self, event: &Event<'_>) {
        let now = self.clock.now();
        let mut state = lock(&self.state);
        let due = state.repeats.due(now);
        let made = record(&self.origin, &state.context, now, event);
        let admitted = state.repeats.admit(now, event.sameness(), made);
        self.send(&mut state, due.into_iter().chain(admitted));
    }

    /// Records what was held back in minutes that are over. Call it now and then, so that the
    /// count of a page that stopped calling goes out.
    pub fn tick(&self) {
        let now = self.clock.now();
        let mut state = lock(&self.state);
        let due = state.repeats.due(now);
        self.send(&mut state, due);
    }

    /// Records everything held back, the counts of repeats among it, even if the run never began,
    /// then waits for every sink, for at most `within` in all. Call it before the run ends, however
    /// it ends.
    pub fn flush(&self, within: Duration) {
        {
            let mut state = lock(&self.state);
            state.begun = true;
            let held = state.repeats.all();
            self.send(&mut state, held);
        }
        for sink in &self.sinks {
            sink.end();
        }
        let deadline = self.clock.now().saturating_add(within);
        for sink in &self.sinks {
            sink.flush(deadline.saturating_since(self.clock.now()));
        }
    }

    /// Seals `records` and gives them to every sink, once the run has begun. Past the bound of
    /// what it holds until then, the run begins rather than lose a record.
    fn send(&self, state: &mut State, records: impl IntoIterator<Item = AuditRecord>) {
        state.held.extend(records);
        if !state.begun && state.held.len() < Limit::QueueDepth.max() {
            return;
        }
        for sealed in state
            .held
            .drain(..)
            .filter_map(|made| state.chain.seal(made))
        {
            for sink in &self.sinks {
                sink.send(&sealed);
            }
        }
    }
}
