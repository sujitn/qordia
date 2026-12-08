//! The desk's interceptors, which see each app's broadcast before it is delivered. While one
//! listens, the desktop agent holds each broadcast; [`Interception`] decides whom to ask and when
//! it goes on, and the runtime tells the pages and releases the broadcast.

use std::sync::{Arc, MutexGuard};

use qordia_core::{InstanceId, Limit, Timestamp, lock};
use qordia_fdc3::{Held, Ticket};
use qordia_modules::{Interception, Loaded, Outcome, Question, Stop, TimedOut, Verdict};
use qordia_types::interception_requested_v1::{InterceptionRequested, InterceptionRequestedType};
use qordia_types::module_manifest_v1::InterceptionPoint;
use serde_json::{Map, Value};

use super::Runtime;
use crate::error::RuntimeError;
use crate::events::Event;

/// The most held broadcasts released at once: each release may hold the next broadcast that
/// waited behind it. What is left waits for the next tick.
const RELEASES: usize =
    (Limit::Windows.max() + Limit::Modules.max()) * (Limit::MessagesBehindBroadcast.max() + 1);

/// The interceptors that listen and the broadcasts held for them. Taken last: it may be taken
/// while the agent is held, and nothing is taken while it is.
pub(super) type Intercepting = Interception<Arc<Broadcast>>;

/// A held broadcast, as its interceptors are told of it. Shared, so the desk keeps one copy.
pub(super) struct Broadcast {
    ticket: Ticket,
    channel: String,
    context: Map<String, Value>,
    metadata: Map<String, Value>,
}

impl Runtime {
    /// `listen_interceptor`: the page `me` of `loaded` starts or stops being asked about
    /// broadcasts as its module's interceptor `id`.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::NoInterceptor`] when the module runs no interceptor `id` on the desk.
    pub(super) fn listen_interceptor(
        &self,
        me: &InstanceId,
        loaded: &Loaded,
        id: String,
        listening: bool,
    ) -> Result<(), RuntimeError> {
        let module = &loaded.module.id;
        let own = |stop: &&Stop| stop.module == *module && stop.interceptor == id;
        let all = self.modules.interceptors(InterceptionPoint::Fdc3Broadcast);
        let Some(stop) = all.iter().find(own).cloned() else {
            let module = module.clone();
            return Err(RuntimeError::NoInterceptor {
                module,
                interceptor: id,
            });
        };
        let asked = self.intercepting().listen(me, stop, listening, self.now());
        self.ask(asked);
        self.release_due();
        Ok(())
    }

    /// `answer_interceptor`: the page `me` answers question `id`: it blocks the broadcast for
    /// the reason `block`, or with none lets it through.
    pub(super) fn answer_interceptor(&self, me: &InstanceId, id: u64, block: Option<String>) {
        let verdict = block.map_or(Verdict::Pass, Verdict::Block);
        let asked = self.intercepting().answer(me, id, verdict, self.now());
        self.ask(asked.into_iter().collect());
        self.release_due();
    }

    /// Whether the agent holds broadcasts for the interceptors. Read with the agent held.
    pub(super) fn holds_broadcasts(&self) -> bool {
        self.intercepting().holds()
    }

    /// Begins the chain of each broadcast in `holds`, which the agent holds. Their releases
    /// wait for [`Runtime::release_due`].
    pub(super) fn intercept(&self, holds: &[Held]) {
        if holds.is_empty() {
            return;
        }
        let order = self.modules.interceptors(InterceptionPoint::Fdc3Broadcast);
        let now = self.now();
        let held = holds.iter().map(|held| {
            // The agent checked that the context is an object.
            let (context, metadata) = held.objects().unwrap_or_default();
            let channel = held.channel.clone();
            let ticket = held.ticket;
            let broadcast = Broadcast {
                ticket,
                channel,
                context,
                metadata,
            };
            (held.from.clone(), held.arrived, Arc::new(broadcast))
        });
        let held: Vec<(InstanceId, Timestamp, Arc<Broadcast>)> = held.collect();
        let mut intercepting = self.intercepting();
        let begun = held.into_iter().filter_map(|(from, arrived, broadcast)| {
            intercepting.begin(order, from, arrived, broadcast, now)
        });
        let asked: Vec<Question<Arc<Broadcast>>> = begun.collect();
        drop(intercepting);
        self.ask(asked);
    }

    /// Lets the interceptors' time pass. A broadcast whose interceptor has not answered in time
    /// goes on, and after [`qordia_modules::STRIKES`] timeouts in a row the interceptor is no
    /// longer asked, until its page listens for it again.
    pub(super) fn interceptors_tick(&self) {
        let (timed_out, asked) = self.intercepting().expire(self.now());
        for TimedOut { stop, suspended } in timed_out {
            let (module, interceptor) = (&stop.module, &stop.interceptor);
            tracing::warn!(
                %module, interceptor, suspended,
                "an interceptor did not answer in time"
            );
            let detail = if suspended {
                format!("{interceptor}: no longer asked, till its page listens for it again")
            } else {
                stop.interceptor
            };
            self.record(None, "interceptor.timedOut", &detail);
        }
        self.ask(asked);
        self.release_due();
    }

    /// The page of `instance` has gone, so it is asked nothing and what it was asked passes. The
    /// broadcast it sent is refused: nobody is left to hear of it, and a page that loads again
    /// starts afresh. The agent has dropped it already if the window closed.
    pub(super) fn interceptors_left(&self, instance: &InstanceId) {
        let (sent, asked) = self.intercepting().left(instance, self.now());
        if let Some(broadcast) = sent {
            self.fdc3_release(broadcast.ticket, false);
        }
        self.ask(asked);
        self.release_due();
    }

    /// Releases each held broadcast whose chain is over, oldest first, and begins the chains of
    /// those the agent holds next.
    pub(super) fn release_due(&self) {
        for _ in 0..RELEASES {
            let Some((broadcast, outcome)) = self.intercepting().next_done() else {
                return;
            };
            let deliver = self.went(&outcome);
            self.fdc3_release(broadcast.ticket, deliver);
        }
    }

    /// Notes what came of a broadcast's chain, and whether the broadcast goes on.
    fn went(&self, outcome: &Outcome) -> bool {
        match outcome {
            Outcome::Deliver => true,
            Outcome::OutOfTime(unasked) => {
                let unasked: Vec<&str> = unasked.iter().map(|s| s.interceptor.as_str()).collect();
                let unasked = unasked.join(", ");
                tracing::warn!(
                    unasked,
                    "a broadcast went on before every interceptor was asked"
                );
                let detail = format!("{unasked}: not asked before the broadcast's time ran out");
                self.record(None, "interceptor.skipped", &detail);
                true
            }
            Outcome::Blocked { by, reason } => {
                tracing::info!(module = %by, reason, "an interceptor blocked a broadcast");
                let detail = if reason.is_empty() {
                    by.to_string()
                } else {
                    format!("{by}: {reason}")
                };
                self.record(None, "interceptor.blocked", &detail);
                false
            }
        }
    }

    /// Tells each page asked what it is asked.
    fn ask(&self, questions: Vec<Question<Arc<Broadcast>>>) {
        for Question {
            id,
            page,
            stop,
            message,
        } in questions
        {
            let event = Event::InterceptionRequested(InterceptionRequested {
                channel_id: message.channel.clone(),
                context: message.context.clone(),
                id,
                interceptor: stop.interceptor,
                metadata: message.metadata.clone(),
                type_: InterceptionRequestedType::InterceptionRequested,
            });
            self.announce(&event, core::slice::from_ref(&page));
        }
    }

    fn now(&self) -> Timestamp {
        self.ports.clock.now()
    }

    fn intercepting(&self) -> MutexGuard<'_, Intercepting> {
        lock(&self.intercepting)
    }
}
