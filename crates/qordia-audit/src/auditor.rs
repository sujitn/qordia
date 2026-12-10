//! The auditor of a run: it makes each event's record, seals it into the run's chain, and gives
//! the line to every sink.

use core::time::Duration;
use std::sync::{Arc, Mutex};

use qordia_core::{Clock, lock};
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
}

impl Auditor {
    /// An auditor whose records `origin` makes and `sinks` carry.
    #[must_use]
    pub fn new(origin: Origin, clock: Arc<dyn Clock>, sinks: Vec<Arc<dyn AuditSink>>) -> Self {
        Self {
            origin,
            clock,
            sinks,
            state: Mutex::default(),
        }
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

    /// Records everything held back, then waits for every sink, for at most `within` in all. Call
    /// it before the run ends, however it ends.
    pub fn flush(&self, within: Duration) {
        {
            let mut state = lock(&self.state);
            let held = state.repeats.all();
            self.send(&mut state, held);
        }
        let deadline = self.clock.now().saturating_add(within);
        for sink in &self.sinks {
            sink.flush(deadline.saturating_since(self.clock.now()));
        }
    }

    fn send(&self, state: &mut State, records: impl IntoIterator<Item = AuditRecord>) {
        for sealed in records
            .into_iter()
            .filter_map(|made| state.chain.seal(made))
        {
            for sink in &self.sinks {
                sink.send(&sealed);
            }
        }
    }
}
