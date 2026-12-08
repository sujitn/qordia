//! The interceptor chain: before a message is delivered, each interceptor at its point sees it in
//! turn and may stop it. Each has [`STOP_TIMEOUT`] to answer, and the whole chain ends
//! [`CHAIN_BUDGET`] after the message arrived, so the app that sent it hears back well before
//! FDC3's 10-second timeout. An interceptor that does not answer in time lets the message
//! through, and after [`STRIKES`] such timeouts in a row it is no longer asked.

use core::time::Duration;
use std::collections::BTreeMap;

use qordia_core::{Limit, Timestamp};

use crate::id::ModuleId;

/// How long one interceptor has to answer.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(1);

/// How long after a message arrives its chain ends, whatever is left of it. Messages that wait
/// behind another's chain spend their budget waiting.
pub const CHAIN_BUDGET: Duration = Duration::from_secs(3);

/// Timeouts in a row after which an interceptor is no longer asked.
pub const STRIKES: u8 = 3;

/// One interceptor of a chain.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stop {
    /// The module that runs it.
    pub module: ModuleId,
    /// Its id.
    pub interceptor: String,
}

/// What an interceptor decides about a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Let it through to the next interceptor, or to delivery.
    Pass,
    /// Stop it, for this reason.
    Block(String),
}

/// What becomes of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Deliver it.
    Deliver,
    /// Deliver it, as the chain's budget ran out before these interceptors were asked.
    OutOfTime(Vec<Stop>),
    /// Do not deliver it.
    Blocked {
        /// The module whose interceptor stopped it.
        by: ModuleId,
        /// Why, at most [`Limit::ErrorMessageChars`] characters.
        reason: String,
    },
}

/// What happens next in a chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Ask the interceptor at position `at` in the chain, which must answer by `deadline`.
    Ask {
        /// Its position, to match its answer with.
        at: usize,
        /// The interceptor.
        stop: Stop,
        /// When its time is up.
        deadline: Timestamp,
    },
    /// The chain is over.
    Done(Outcome),
}

/// An interceptor that ran out of time, and what happens next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expired {
    /// The interceptor.
    pub stop: Stop,
    /// Whether it had all of [`STOP_TIMEOUT`], so the timeout counts against it. It does not when
    /// the chain's budget cut its time short.
    pub strike: bool,
    /// What happens next.
    pub next: Step,
}

/// The chain for one message.
#[derive(Debug)]
pub struct Chain {
    stops: Vec<Stop>,
    at: usize,
    deadline: Timestamp,
    /// Whether the budget cut the deadline short.
    cut: bool,
    budget_ends: Timestamp,
}

impl Chain {
    /// Starts the chain of `stops`, in order, for a message that arrived at `arrived`.
    #[must_use]
    pub fn begin(mut stops: Vec<Stop>, arrived: Timestamp, now: Timestamp) -> (Self, Step) {
        stops.truncate(Limit::InterceptorsPerChain.max());
        let budget_ends = arrived.saturating_add(CHAIN_BUDGET);
        let mut chain = Self {
            stops,
            at: 0,
            deadline: now,
            cut: false,
            budget_ends,
        };
        let step = chain.ask(now);
        (chain, step)
    }

    /// The answer of the interceptor at position `at`. `None` when it is not the one asked, or its
    /// time is up at `now`, which [`Self::expire`] then reports.
    pub fn answer(&mut self, at: usize, verdict: Verdict, now: Timestamp) -> Option<Step> {
        if at != self.at || at >= self.stops.len() || now >= self.deadline {
            return None;
        }
        if let Verdict::Block(reason) = verdict {
            let by = self.stops.get(at)?.module.clone();
            let reason = Limit::ErrorMessageChars.cut(&reason);
            self.at = self.stops.len();
            return Some(Step::Done(Outcome::Blocked { by, reason }));
        }
        self.at += 1;
        Some(self.ask(now))
    }

    /// Moves past the interceptor asked, whatever its time, as when it no longer listens. It
    /// counts no timeout. `None` once the chain is over.
    pub fn withdraw(&mut self, now: Timestamp) -> Option<Step> {
        if self.at >= self.stops.len() {
            return None;
        }
        self.at += 1;
        Some(self.ask(now))
    }

    /// The interceptor asked, when it has run out of time at `now`. `None` while it still has
    /// time, and once the chain is over.
    pub fn expire(&mut self, now: Timestamp) -> Option<Expired> {
        if now < self.deadline {
            return None;
        }
        let stop = self.stops.get(self.at)?.clone();
        let strike = !self.cut;
        self.at += 1;
        let next = self.ask(now);
        Some(Expired { stop, strike, next })
    }

    /// Asks the interceptor at `self.at`, unless the chain or its budget is used up.
    fn ask(&mut self, now: Timestamp) -> Step {
        if now >= self.budget_ends && self.at < self.stops.len() {
            let unasked = self.stops.split_off(self.at);
            return Step::Done(Outcome::OutOfTime(unasked));
        }
        let Some(stop) = self.stops.get(self.at) else {
            return Step::Done(Outcome::Deliver);
        };
        let own = now.saturating_add(STOP_TIMEOUT);
        self.deadline = own.min(self.budget_ends);
        self.cut = self.deadline < own;
        debug_assert!(self.deadline > now);
        Step::Ask {
            at: self.at,
            stop: stop.clone(),
            deadline: self.deadline,
        }
    }
}

/// Timeouts in a row, by interceptor, with when the last was counted.
#[derive(Debug, Default)]
pub struct Strikes(BTreeMap<Stop, (u8, Timestamp)>);

impl Strikes {
    /// Counts a timeout, at `now`, of `stop` asked at `asked`. A question asked before the last
    /// timeout counted waited out the same stall, so it does not count again. Returns `true`
    /// when this timeout stops `stop` from being asked.
    pub fn timed_out(&mut self, stop: &Stop, asked: Timestamp, now: Timestamp) -> bool {
        let count = match self.0.get(stop) {
            Some(&(_, last)) if asked < last => return false,
            Some(&(count, _)) => count.saturating_add(1),
            None => 1,
        };
        self.0.insert(stop.clone(), (count, now));
        debug_assert!(self.0.len() <= Limit::Modules.max() * Limit::ContributionsPerModule.max());
        count == STRIKES
    }

    /// Counts an answer in time from `stop`, which clears its count unless it is already out.
    pub fn answered(&mut self, stop: &Stop) {
        if !self.suspended(stop) {
            self.0.remove(stop);
        }
    }

    /// Whether `stop` is no longer asked.
    #[must_use]
    pub fn suspended(&self, stop: &Stop) -> bool {
        self.0.get(stop).is_some_and(|&(count, _)| count >= STRIKES)
    }

    /// Forgets the timeouts of `stop`, as when its page listens for it again.
    pub fn forget(&mut self, stop: &Stop) {
        self.0.remove(stop);
    }
}
