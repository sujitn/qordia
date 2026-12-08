//! The desk's interception of messages: who is asked, in what order, what passes, what is dropped,
//! and the order in which messages go on.
#![cfg(test)]

use std::collections::BTreeMap;

use proptest::prelude::*;
use qordia_core::{InstanceId, Timestamp};
use qordia_modules::{
    CHAIN_BUDGET, Interception, ModuleId, Outcome, Question, STRIKES, Stop, TimedOut, Verdict,
};

fn ms(millis: u64) -> Timestamp {
    Timestamp::from_millis(millis)
}

fn instance(name: &str) -> InstanceId {
    InstanceId::parse(name).unwrap()
}

/// The interceptor of module `acme.<name>`.
fn interceptor(name: &str) -> Stop {
    Stop {
        module: ModuleId::parse(&format!("acme.{name}")).unwrap(),
        interceptor: format!("acme.{name}.broadcasts"),
    }
}

/// Interception where the audit's page, then the guard's, listen: their interceptors, in order.
fn listened() -> (Interception<u32>, [Stop; 2]) {
    let mut interception = Interception::default();
    let order = [interceptor("audit"), interceptor("guard")];
    for (stop, page) in order.iter().zip(["audit", "guard"]) {
        let asked = interception.listen(&instance(page), stop.clone(), true, ms(0));
        assert_eq!(asked, []);
    }
    (interception, order)
}

fn asked_of(question: Option<&Question<u32>>) -> Option<(&str, u32)> {
    question.map(|q| (q.page.as_str(), q.message))
}

fn done(interception: &mut Interception<u32>) -> Vec<(u32, Outcome)> {
    std::iter::from_fn(|| interception.next_done()).collect()
}

#[test]
fn a_message_waits_for_each_listening_interceptor_in_order() {
    let (mut interception, order) = listened();
    assert!(interception.holds());
    let first = interception
        .begin(&order, instance("blotter"), ms(0), 7, ms(0))
        .unwrap();
    assert_eq!((first.page.as_str(), &first.stop), ("audit", &order[0]));
    assert_eq!(done(&mut interception), []);
    let second = interception.answer(&first.page, first.id, Verdict::Pass, ms(10));
    assert_eq!(asked_of(second.as_ref()), Some(("guard", 7)));
    let second = second.unwrap();
    let block = Verdict::Block("not now".to_owned());
    assert_eq!(
        interception.answer(&second.page, second.id, block, ms(20)),
        None
    );
    let blocked = Outcome::Blocked {
        by: order[1].module.clone(),
        reason: "not now".to_owned(),
    };
    assert_eq!(done(&mut interception), [(7, blocked)]);
}

#[test]
fn only_the_page_asked_answers_and_only_in_time() {
    let (mut interception, order) = listened();
    let first = interception
        .begin(&order, instance("blotter"), ms(0), 7, ms(0))
        .unwrap();
    let guard = instance("guard");
    assert_eq!(
        interception.answer(&guard, first.id, Verdict::Pass, ms(10)),
        None
    );
    assert_eq!(
        interception.answer(&first.page, first.id, Verdict::Pass, ms(1000)),
        None
    );
    let (timed_out, next) = interception.expire(ms(1000));
    let audit = TimedOut {
        stop: order[0].clone(),
        suspended: false,
    };
    assert_eq!(timed_out, [audit]);
    assert_eq!(asked_of(next.first()), Some(("guard", 7)));
    assert_eq!(
        interception.answer(&first.page, first.id, Verdict::Pass, ms(1010)),
        None
    );
    assert_eq!(done(&mut interception), []);
}

#[test]
fn a_page_that_stops_listening_or_goes_lets_the_message_through() {
    let (mut interception, order) = listened();
    let first = interception
        .begin(&order, instance("blotter"), ms(0), 7, ms(0))
        .unwrap();
    let next = interception.listen(&first.page, order[0].clone(), false, ms(10));
    assert_eq!(asked_of(next.first()), Some(("guard", 7)));
    assert_eq!(
        interception.left(&instance("guard"), ms(20)),
        (None, vec![])
    );
    assert_eq!(done(&mut interception), [(7, Outcome::Deliver)]);
    assert!(!interception.holds(), "nobody listens");
    let unasked = interception.begin(&order, instance("blotter"), ms(30), 8, ms(30));
    assert_eq!(unasked, None);
    assert_eq!(done(&mut interception), [(8, Outcome::Deliver)]);
}

#[test]
fn messages_go_on_oldest_first() {
    let (mut interception, order) = listened();
    interception.listen(&instance("guard"), order[1].clone(), false, ms(0));
    for (n, sender) in ["blotter", "chart", "news"].into_iter().enumerate() {
        let message = u32::try_from(n).unwrap();
        assert!(
            interception
                .begin(&order, instance(sender), ms(0), message, ms(0))
                .is_some()
        );
    }
    let (timed_out, next) = interception.expire(ms(1000));
    assert_eq!((timed_out.len(), next), (3, vec![]));
    let messages: Vec<u32> = done(&mut interception)
        .into_iter()
        .map(|(m, _)| m)
        .collect();
    assert_eq!(messages, [0, 1, 2]);
}

#[test]
fn what_is_left_of_a_message_goes_with_its_sender_or_its_next_message() {
    let (mut interception, order) = listened();
    let blotter = instance("blotter");
    let first = interception
        .begin(&order, blotter.clone(), ms(0), 7, ms(0))
        .unwrap();
    let again = interception
        .begin(&order, blotter.clone(), ms(10), 8, ms(10))
        .unwrap();
    assert_eq!(
        interception.answer(&first.page, first.id, Verdict::Pass, ms(20)),
        None
    );
    assert_eq!(asked_of(Some(&again)), Some(("audit", 8)));
    assert_eq!(interception.left(&blotter, ms(30)), (Some(8), vec![]));
    assert_eq!(
        interception.answer(&again.page, again.id, Verdict::Pass, ms(40)),
        None
    );
    let (timed_out, _) = interception.expire(ms(5000));
    assert_eq!((timed_out, done(&mut interception)), (vec![], vec![]));
}

#[test]
fn an_interceptor_out_of_time_too_often_is_asked_again_once_it_listens_again() {
    let (mut interception, order) = listened();
    let audit = instance("audit");
    interception.listen(&instance("guard"), order[1].clone(), false, ms(0));
    let mut now = 0;
    for n in 1..=STRIKES + 1 {
        let begun = interception.begin(&order, instance("blotter"), ms(now), 1, ms(now));
        now += 1000;
        let (timed_out, _) = interception.expire(ms(now));
        if n <= STRIKES {
            assert!(begun.is_some());
            let suspended = TimedOut {
                stop: order[0].clone(),
                suspended: n == STRIKES,
            };
            assert_eq!(timed_out, [suspended]);
        } else {
            assert_eq!((begun, timed_out), (None, vec![]), "it is no longer asked");
        }
    }
    assert!(!interception.holds());
    interception.listen(&audit, order[0].clone(), true, ms(now));
    assert!(interception.holds());
}

#[test]
fn a_stall_counts_once_however_many_messages_it_held_up() {
    let (mut interception, order) = listened();
    interception.listen(&instance("guard"), order[1].clone(), false, ms(0));
    for sender in SENDERS {
        assert!(
            interception
                .begin(&order, instance(sender), ms(0), 1, ms(0))
                .is_some()
        );
    }
    let (timed_out, _) = interception.expire(ms(1000));
    let once = TimedOut {
        stop: order[0].clone(),
        suspended: false,
    };
    assert_eq!(timed_out, vec![once; SENDERS.len()]);
    for n in 2..=STRIKES {
        let now = u64::from(n) * 2000;
        assert!(
            interception
                .begin(&order, instance("blotter"), ms(now), 1, ms(now))
                .is_some()
        );
        let (timed_out, _) = interception.expire(ms(now + 1000));
        let suspended = TimedOut {
            stop: order[0].clone(),
            suspended: n == STRIKES,
        };
        assert_eq!(timed_out, [suspended]);
    }
    assert!(!interception.holds());
}

#[test]
fn a_message_that_waited_out_its_budget_names_who_was_not_asked() {
    let (mut interception, order) = listened();
    let budget = u64::try_from(CHAIN_BUDGET.as_millis()).unwrap();
    let begun = interception.begin(&order, instance("blotter"), ms(0), 7, ms(budget));
    assert_eq!(begun, None);
    assert_eq!(
        done(&mut interception),
        [(7, Outcome::OutOfTime(order.to_vec()))]
    );
}

/// One thing that happens to the desk's interception.
#[derive(Clone, Copy, Debug)]
enum Act {
    Begin(usize),
    Answer(usize, bool),
    Wait(u64),
    Listen(usize, bool),
    Leave(usize),
    Take,
}

const SENDERS: [&str; 3] = ["blotter", "chart", "news"];
const PAGES: [&str; 2] = ["audit", "guard"];

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        (0..3_usize).prop_map(Act::Begin),
        (0..4_usize, any::<bool>()).prop_map(|(n, pass)| Act::Answer(n, pass)),
        (0..1500_u64).prop_map(Act::Wait),
        (0..2_usize, any::<bool>()).prop_map(|(n, on)| Act::Listen(n, on)),
        (0..5_usize).prop_map(Act::Leave),
        Just(Act::Take),
    ]
}

/// What the property test knows: each sender's message not yet taken, and the open questions.
#[derive(Default)]
struct Model {
    live: BTreeMap<InstanceId, u32>,
    sent_by: BTreeMap<u32, InstanceId>,
    questions: Vec<Question<u32>>,
    next: u32,
}

impl Model {
    fn take(&mut self, interception: &mut Interception<u32>) -> Result<(), TestCaseError> {
        while let Some((message, _)) = interception.next_done() {
            let sender = &self.sent_by[&message];
            prop_assert_eq!(
                self.live.remove(sender),
                Some(message),
                "taken once, while live"
            );
        }
        Ok(())
    }

    fn apply(
        &mut self,
        interception: &mut Interception<u32>,
        act: Act,
        now: &mut u64,
        order: &[Stop],
    ) -> Result<(), TestCaseError> {
        let at = ms(*now);
        let asked = match act {
            Act::Begin(n) => {
                let from = instance(SENDERS[n]);
                self.next += 1;
                self.live.insert(from.clone(), self.next);
                self.sent_by.insert(self.next, from.clone());
                interception
                    .begin(order, from, at, self.next, at)
                    .into_iter()
                    .collect()
            }
            Act::Answer(n, pass) => {
                let Some(q) = self.questions.get(n).cloned() else {
                    return Ok(());
                };
                let verdict = if pass {
                    Verdict::Pass
                } else {
                    Verdict::Block("no".to_owned())
                };
                interception
                    .answer(&q.page, q.id, verdict, at)
                    .into_iter()
                    .collect()
            }
            Act::Wait(millis) => {
                *now += millis;
                interception.expire(ms(*now)).1
            }
            Act::Listen(n, on) => {
                interception.listen(&instance(PAGES[n]), order[n].clone(), on, at)
            }
            Act::Leave(n) => {
                let page = instance(
                    SENDERS
                        .iter()
                        .chain(&PAGES)
                        .nth(n)
                        .copied()
                        .unwrap_or("news"),
                );
                let (sent, asked) = interception.left(&page, at);
                prop_assert_eq!(sent, self.live.remove(&page), "what is left of its message");
                asked
            }
            Act::Take => return self.take(interception),
        };
        self.questions.extend(asked);
        Ok(())
    }
}

proptest! {
    #[test]
    fn every_message_goes_on_once_unless_its_sender_left_or_sent_again(
        acts in prop::collection::vec(act(), 0..40),
    ) {
        let order = [interceptor("audit"), interceptor("guard")];
        let mut interception = Interception::default();
        let mut model = Model::default();
        let mut now = 0;
        for act in acts {
            model.apply(&mut interception, act, &mut now, &order)?;
        }
        // Each chain ends within its budget, so time running out ends them all.
        let budget = u64::try_from(CHAIN_BUDGET.as_millis()).unwrap();
        for _ in 0..=order.len() {
            now += budget;
            interception.expire(ms(now));
        }
        model.take(&mut interception)?;
        prop_assert!(model.live.is_empty(), "{:?}", model.live);
    }
}
