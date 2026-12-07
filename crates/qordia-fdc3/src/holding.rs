//! Broadcasts held while the desk's interceptors look at them. What the same instance sends
//! meanwhile waits behind its broadcast, so the instance is answered in the order it asked.

use core::time::Duration;
use std::collections::VecDeque;

use qordia_core::{InstanceId, Limit, Timestamp};
use qordia_modules::CHAIN_BUDGET;
use qordia_types::fdc3::{
    AgentResponse, AppRequest, AppRequestMeta, BroadcastRequestPayload, ChannelError, Context,
    ContextMetadata,
};
use serde_json::{Map, Value};

use crate::agent::{Agent, Rejection};
use crate::codec;
use crate::delivery::{self, Delivery};
use crate::turn::Turn;

/// The longest a broadcast is held: longer than the runtime gives the interceptors, and well
/// within FDC3's 10-second timeout. One held longer is delivered, should its release never
/// come, since interceptors fail open.
const HELD_FOR: Duration = Duration::from_secs(5);
const _: () = assert!(HELD_FOR.as_millis() > CHAIN_BUDGET.as_millis());

/// Names a held broadcast in [`crate::Input::Release`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticket(u64);

/// A broadcast the agent holds until [`crate::Input::Release`] says whether to deliver it.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// Names it in the release.
    pub ticket: Ticket,
    /// The instance that sent it.
    pub from: InstanceId,
    /// When the app sent it. A broadcast that waited behind another was held later.
    pub arrived: Timestamp,
    /// The channel it is for.
    pub channel: String,
    /// The context.
    pub context: Context,
    /// Its metadata, which names the app that sent it, as the apps that get it will see it.
    pub metadata: ContextMetadata,
}

impl Held {
    /// Its context and metadata as JSON objects, as pages hear of them. `None` for a context
    /// that is not an object.
    #[must_use]
    pub fn objects(&self) -> Option<(Map<String, Value>, Map<String, Value>)> {
        delivery::objects(&self.context, &self.metadata)
    }
}

/// One instance's held broadcast, and what came for the instance since.
#[derive(Debug)]
pub(crate) struct Holding {
    ticket: Ticket,
    arrived: Timestamp,
    request: AppRequestMeta,
    channel: String,
    delivery: Delivery,
    behind: VecDeque<Behind>,
}

/// What waits behind a held broadcast, in the order it came.
#[derive(Debug)]
pub(crate) enum Behind {
    /// A request the instance sent, and when it arrived.
    Request(Timestamp, Box<AppRequest>),
    /// The user put the instance on a user channel, or on none.
    UserChannel(Option<String>),
}

impl Agent {
    /// Whether broadcasts from now on wait for [`crate::Input::Release`], so the runtime can
    /// show each to the desk's interceptors first. Broadcasts held already still wait.
    pub fn hold_broadcasts(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// Broadcasts what `from` sent at `arrived`, or holds it when broadcasts are held. Gives the
    /// response, unless it is held.
    pub(crate) fn broadcast(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequestMeta,
        payload: BroadcastRequestPayload,
        arrived: Timestamp,
    ) -> Option<AgentResponse> {
        let done = match self.broadcast_delivery(turn, from, payload) {
            Ok((channel, delivery)) if self.hold => {
                self.tickets = self.tickets.wrapping_add(1);
                let ticket = Ticket(self.tickets);
                turn.hold(Held {
                    ticket,
                    from: from.clone(),
                    arrived,
                    channel: channel.clone(),
                    context: delivery.context.clone(),
                    metadata: delivery.metadata.clone(),
                });
                let behind = VecDeque::new();
                let holding = Holding {
                    ticket,
                    arrived,
                    request,
                    channel,
                    delivery,
                    behind,
                };
                let earlier = self.holding.insert(from.clone(), holding);
                debug_assert!(
                    earlier.is_none(),
                    "an instance has one held broadcast at a time"
                );
                return None;
            }
            Ok((channel, delivery)) => {
                self.send_broadcast(turn, from, &channel, delivery);
                Ok(())
            }
            Err(error) => Err(error),
        };
        Some(AgentResponse::BroadcastResponse {
            meta: self.reply(turn, from, &request),
            payload: codec::done(done),
        })
    }

    /// Delivers each broadcast held for [`HELD_FOR`] or longer. Only time passing does, so what
    /// the agent holds or launches next goes out with a tick.
    pub(crate) fn release_overdue(&mut self, turn: &mut Turn<'_>) {
        let now = turn.now();
        let overdue = |_: &InstanceId, holding: &mut Holding| {
            now.saturating_since(holding.arrived) >= HELD_FOR
        };
        let overdue: Vec<(InstanceId, Holding)> = self.holding.extract_if(.., overdue).collect();
        for (from, holding) in overdue {
            self.end_hold(turn, &from, holding, true);
        }
    }

    /// Delivers the broadcast held as `ticket`, or refuses it. The ticket of an instance that
    /// has gone or reloaded since names nothing.
    pub(crate) fn release(&mut self, turn: &mut Turn<'_>, ticket: Ticket, deliver: bool) {
        let named = |_: &InstanceId, holding: &mut Holding| holding.ticket == ticket;
        let held = self.holding.extract_if(.., named).next();
        if let Some((from, holding)) = held {
            self.end_hold(turn, &from, holding, deliver);
        }
    }

    /// Delivers `from`'s held broadcast, or refuses it with `AccessDenied`, then answers what
    /// `from` sent since, until another of its broadcasts is held.
    fn end_hold(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        holding: Holding,
        deliver: bool,
    ) {
        let done = if deliver {
            self.send_broadcast(turn, from, &holding.channel, holding.delivery);
            Ok(())
        } else {
            Err(ChannelError::AccessDenied)
        };
        let payload = codec::done(done);
        self.answer_later(turn, from, &holding.request, |meta| {
            AgentResponse::BroadcastResponse { meta, payload }
        });
        let mut behind = holding.behind;
        debug_assert!(behind.len() <= Limit::MessagesBehindBroadcast.max());
        while let Some(next) = behind.pop_front() {
            match next {
                Behind::Request(arrived, request) => {
                    self.respond(turn, from, *request, arrived);
                }
                Behind::UserChannel(id) => self.switch(turn, from, id),
            }
            if let Some(holding) = self.holding.get_mut(from) {
                holding.behind = behind;
                return;
            }
        }
    }
}

impl Holding {
    /// # Errors
    ///
    /// [`Rejection::Limit`] when [`Limit::MessagesBehindBroadcast`] wait already.
    pub(crate) fn queue(&mut self, next: Behind) -> Result<(), Rejection> {
        Limit::MessagesBehindBroadcast.check(self.behind.len() + 1)?;
        self.behind.push_back(next);
        Ok(())
    }
}
