//! The desk's interceptors at work: the page that listens for each, the questions they were
//! asked, and the messages whose chains are over. Each message waits for the interceptors that
//! listen, in turn (see [`Chain`]). One whose page stops listening, or goes, passes at once.
//! The message of an instance that goes is handed back, as nobody is left to hear what comes of
//! it.

use std::collections::{BTreeMap, VecDeque};

use qordia_core::{InstanceId, Limit, Timestamp};

use crate::chain::{Chain, Outcome, Step, Stop, Strikes, Verdict};

/// A question for the page that listens for an interceptor: whether `message` goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question<M> {
    /// Names it in the answer.
    pub id: u64,
    /// The page asked.
    pub page: InstanceId,
    /// The interceptor asked.
    pub stop: Stop,
    /// The message.
    pub message: M,
}

/// An interceptor that did not answer in all of its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedOut {
    /// The interceptor.
    pub stop: Stop,
    /// Whether this timeout stops it from being asked, as the [`crate::STRIKES`]th in a row.
    pub suspended: bool,
}

/// The interceptors that listen, the messages they look at and the messages that may go on.
/// Each instance has at most one message here, as the agent holds one per instance.
#[derive(Debug)]
pub struct Interception<M> {
    /// The page that listens for each interceptor.
    listening: BTreeMap<Stop, InstanceId>,
    /// The chain of each message that waits for an answer, by the question's number.
    asked: BTreeMap<u64, Asked<M>>,
    /// The messages whose chains are over, oldest first, with the instance that sent each.
    done: VecDeque<(InstanceId, M, Outcome)>,
    strikes: Strikes,
    /// The number of the last question.
    questions: u64,
}

/// A message whose chain waits on one interceptor's page.
#[derive(Debug)]
struct Asked<M> {
    from: InstanceId,
    message: M,
    chain: Chain,
    /// The interceptor's position in the chain.
    at: usize,
    stop: Stop,
    page: InstanceId,
    /// When the interceptor was asked.
    when: Timestamp,
}

impl<M> Default for Interception<M> {
    fn default() -> Self {
        Self {
            listening: BTreeMap::new(),
            asked: BTreeMap::new(),
            done: VecDeque::new(),
            strikes: Strikes::default(),
            questions: 0,
        }
    }
}

impl<M: Clone> Interception<M> {
    /// Whether messages wait for interceptors: while one that is still asked listens.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.listening
            .keys()
            .any(|stop| !self.strikes.suspended(stop))
    }

    /// Begins the chain of `message`, which `from` sent at `arrived`, of the interceptors in
    /// `order` that listen and are still asked. What is left of an earlier message of `from` is
    /// dropped: a new one means the agent no longer holds it. Returns the question to send.
    pub fn begin(
        &mut self,
        order: &[Stop],
        from: InstanceId,
        arrived: Timestamp,
        message: M,
        now: Timestamp,
    ) -> Option<Question<M>> {
        self.take_from(&from);
        let stops = order.iter().filter(|stop| self.page(stop).is_some());
        let (chain, step) = Chain::begin(stops.cloned().collect(), arrived, now);
        let question = self.step(from, message, chain, step, now);
        debug_assert!(
            self.asked.len() + self.done.len() <= Limit::Windows.max() + Limit::Modules.max()
        );
        question
    }

    /// The page `page` answers question `id` with `verdict`. An answer from a page not asked it,
    /// or after its time is up, changes nothing. Returns the next question to send.
    pub fn answer(
        &mut self,
        page: &InstanceId,
        id: u64,
        verdict: Verdict,
        now: Timestamp,
    ) -> Option<Question<M>> {
        let asked = self
            .asked
            .get_mut(&id)
            .filter(|asked| asked.page == *page)?;
        let step = asked.chain.answer(asked.at, verdict, now)?;
        let asked = self.asked.remove(&id)?;
        self.strikes.answered(&asked.stop);
        self.step(asked.from, asked.message, asked.chain, step, now)
    }

    /// The questions whose time is up at `now`, and their chains go on. Each that had all of its
    /// interceptor's time counts against the interceptor, once for each stall. Returns those
    /// interceptors, and the next questions to send.
    pub fn expire(&mut self, now: Timestamp) -> (Vec<TimedOut>, Vec<Question<M>>) {
        let mut expired = Vec::new();
        for (id, asked) in &mut self.asked {
            expired.extend(asked.chain.expire(now).map(|expired| (*id, expired)));
        }
        let (mut timed_out, mut questions) = (Vec::new(), Vec::new());
        for (id, expired) in expired {
            let Some(asked) = self.asked.remove(&id) else {
                continue;
            };
            if expired.strike {
                let suspended = self.strikes.timed_out(&expired.stop, asked.when, now);
                timed_out.push(TimedOut {
                    stop: expired.stop,
                    suspended,
                });
            }
            questions.extend(self.step(asked.from, asked.message, asked.chain, expired.next, now));
        }
        (timed_out, questions)
    }

    /// The page `page` starts or stops listening for `stop`. Once it listens, `stop` is asked
    /// again even after timeouts; once it stops, what it was asked for `stop` passes. Returns the
    /// next questions to send.
    pub fn listen(
        &mut self,
        page: &InstanceId,
        stop: Stop,
        listening: bool,
        now: Timestamp,
    ) -> Vec<Question<M>> {
        if listening {
            self.strikes.forget(&stop);
            self.listening.insert(stop, page.clone());
            return Vec::new();
        }
        if self.listening.get(&stop) == Some(page) {
            self.listening.remove(&stop);
        }
        self.withdraw(|asked| asked.page == *page && asked.stop == stop, now)
    }

    /// The page `page` has gone. It listens for nothing, and what it was asked passes. Returns
    /// the message it sent, which no longer waits for interceptors, and the next questions to send.
    pub fn left(&mut self, page: &InstanceId, now: Timestamp) -> (Option<M>, Vec<Question<M>>) {
        self.listening.retain(|_, listener| listener != page);
        let sent = self.take_from(page);
        (sent, self.withdraw(|asked| asked.page == *page, now))
    }

    /// The oldest message whose chain is over, and what becomes of it.
    pub fn next_done(&mut self) -> Option<(M, Outcome)> {
        let (_, message, outcome) = self.done.pop_front()?;
        Some((message, outcome))
    }

    /// The page that listens for `stop`, while it is still asked.
    fn page(&self, stop: &Stop) -> Option<&InstanceId> {
        self.listening
            .get(stop)
            .filter(|_| !self.strikes.suspended(stop))
    }

    /// Takes out the message `from` sent, wherever its chain is.
    fn take_from(&mut self, from: &InstanceId) -> Option<M> {
        let asked = self.asked.extract_if(.., |_, asked| asked.from == *from);
        let mut sent: Vec<M> = asked.map(|(_, asked)| asked.message).collect();
        if let Some(at) = self.done.iter().position(|(sender, ..)| sender == from) {
            sent.extend(self.done.remove(at).map(|(_, message, _)| message));
        }
        debug_assert!(sent.len() <= 1, "one message for each instance");
        sent.pop()
    }

    /// Moves past the interceptor each question that `picks` accepts was asked of.
    fn withdraw(&mut self, picks: impl Fn(&Asked<M>) -> bool, now: Timestamp) -> Vec<Question<M>> {
        let picked: Vec<(u64, Asked<M>)> =
            self.asked.extract_if(.., |_, asked| picks(asked)).collect();
        let mut questions = Vec::new();
        for (_, mut asked) in picked {
            match asked.chain.withdraw(now) {
                Some(step) => {
                    questions.extend(self.step(asked.from, asked.message, asked.chain, step, now));
                }
                // Not reached, as a chain that asks is not over. Should it be, the message goes on.
                None => self
                    .done
                    .push_back((asked.from, asked.message, Outcome::Deliver)),
            }
        }
        questions
    }

    /// Takes the `next` step of the chain of `message`. It asks the next interceptor, passed over
    /// if its page no longer listens, or notes the outcome once the chain is over.
    fn step(
        &mut self,
        from: InstanceId,
        message: M,
        mut chain: Chain,
        mut next: Step,
        now: Timestamp,
    ) -> Option<Question<M>> {
        for _ in 0..=Limit::InterceptorsPerChain.max() {
            let (at, stop) = match next {
                Step::Done(outcome) => {
                    self.done.push_back((from, message, outcome));
                    return None;
                }
                Step::Ask { at, stop, .. } => (at, stop),
            };
            if let Some(page) = self.page(&stop).cloned() {
                self.questions = self.questions.wrapping_add(1);
                let id = self.questions;
                let question = Question {
                    id,
                    page: page.clone(),
                    stop: stop.clone(),
                    message: message.clone(),
                };
                self.asked.insert(
                    id,
                    Asked {
                        from,
                        message,
                        chain,
                        at,
                        stop,
                        page,
                        when: now,
                    },
                );
                return Some(question);
            }
            match chain.withdraw(now) {
                Some(after) => next = after,
                None => break,
            }
        }
        // Not reached: a chain that asks is not over, and each withdrawal moves it on. Should it
        // be, the message goes on, as interceptors fail open.
        self.done.push_back((from, message, Outcome::Deliver));
        None
    }
}
