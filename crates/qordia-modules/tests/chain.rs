//! The interceptor chain: order, verdicts, timeouts, the budget, and strikes.
#![cfg(test)]

use core::time::Duration;

use proptest::prelude::*;
use qordia_core::{Limit, Timestamp};
use qordia_modules::{
    CHAIN_BUDGET, Chain, Expired, ModuleId, Outcome, STOP_TIMEOUT, STRIKES, Step, Stop, Strikes,
    Verdict,
};

fn at(millis: u64) -> Timestamp {
    Timestamp::from_millis(millis)
}

fn stop(n: usize) -> Stop {
    let module = ModuleId::parse(&format!("acme.m{n}")).unwrap();
    Stop {
        module,
        interceptor: format!("acme.m{n}.watch"),
    }
}

fn stops(count: usize) -> Vec<Stop> {
    (0..count).map(stop).collect()
}

fn asks(step: &Step) -> Option<(usize, Timestamp)> {
    match step {
        Step::Ask { at, deadline, .. } => Some((*at, *deadline)),
        Step::Done(_) => None,
    }
}

const SECOND: u64 = 1000;

#[test]
fn an_empty_chain_delivers_at_once() {
    let (_, step) = Chain::begin(Vec::new(), at(0), at(0));
    assert_eq!(step, Step::Done(Outcome::Deliver));
}

#[test]
fn interceptors_are_asked_in_turn() {
    let (mut chain, step) = Chain::begin(stops(2), at(0), at(10));
    assert_eq!(
        step,
        Step::Ask {
            at: 0,
            stop: stop(0),
            deadline: at(10 + SECOND)
        }
    );
    let step = chain.answer(0, Verdict::Pass, at(20)).unwrap();
    assert_eq!(asks(&step), Some((1, at(20 + SECOND))));
    assert_eq!(
        chain.answer(1, Verdict::Pass, at(30)),
        Some(Step::Done(Outcome::Deliver))
    );
    assert_eq!(
        chain.answer(1, Verdict::Pass, at(40)),
        None,
        "the chain is over"
    );
}

#[test]
fn a_block_ends_the_chain_with_a_bounded_reason() {
    let (mut chain, _) = Chain::begin(stops(3), at(0), at(0));
    assert_eq!(
        chain.answer(1, Verdict::Pass, at(1)),
        None,
        "not the one asked"
    );
    let long = "x".repeat(Limit::ErrorMessageChars.max() + 10);
    let Some(Step::Done(Outcome::Blocked { by, reason })) =
        chain.answer(0, Verdict::Block(long), at(2))
    else {
        panic!("blocked");
    };
    assert_eq!(by, stop(0).module);
    assert_eq!(reason.chars().count(), Limit::ErrorMessageChars.max());
    assert_eq!(chain.answer(1, Verdict::Pass, at(3)), None);
}

#[test]
fn an_interceptor_out_of_time_passes() {
    let (mut chain, _) = Chain::begin(stops(2), at(0), at(0));
    assert_eq!(chain.expire(at(SECOND - 1)), None, "it still has time");
    let Expired {
        stop: late,
        strike,
        next,
    } = chain.expire(at(SECOND)).unwrap();
    assert_eq!((late, strike), (stop(0), true));
    assert_eq!(asks(&next), Some((1, at(2 * SECOND))));
    assert_eq!(
        chain.answer(0, Verdict::Block("late".to_owned()), at(SECOND + 1)),
        None
    );
    let expired = chain.expire(at(2 * SECOND)).unwrap();
    assert_eq!(
        (expired.stop, expired.next),
        (stop(1), Step::Done(Outcome::Deliver))
    );
    assert_eq!(chain.expire(at(9 * SECOND)), None);
}

#[test]
fn an_answer_after_the_deadline_is_not_taken() {
    let (mut chain, _) = Chain::begin(stops(1), at(0), at(0));
    let block = Verdict::Block("too late".to_owned());
    assert_eq!(chain.answer(0, block, at(SECOND)), None);
    let expired = chain.expire(at(SECOND)).unwrap();
    assert_eq!(expired.next, Step::Done(Outcome::Deliver));
}

#[test]
fn the_budget_counts_from_when_the_message_arrived() {
    let budget = u64::try_from(CHAIN_BUDGET.as_millis()).unwrap();
    let (_, step) = Chain::begin(stops(1), at(0), at(budget));
    assert_eq!(
        step,
        Step::Done(Outcome::OutOfTime(stops(1))),
        "it waited out its budget behind another"
    );
    let (mut chain, step) = Chain::begin(stops(4), at(0), at(budget - 300));
    assert_eq!(
        asks(&step),
        Some((0, at(budget))),
        "the deadline is cut to the budget"
    );
    let expired = chain.expire(at(budget)).unwrap();
    assert!(!expired.strike, "the budget cut its time short");
    let unasked = stops(4).split_off(1);
    assert_eq!(expired.next, Step::Done(Outcome::OutOfTime(unasked)));
}

#[test]
fn an_interceptor_withdrawn_is_passed_over_whatever_its_time() {
    let (mut chain, _) = Chain::begin(stops(3), at(0), at(0));
    let next = chain.withdraw(at(10)).unwrap();
    assert_eq!(asks(&next), Some((1, at(10 + SECOND))));
    assert_eq!(
        chain.answer(0, Verdict::Pass, at(20)),
        None,
        "it is no longer asked"
    );
    let next = chain.withdraw(at(5 * SECOND)).unwrap();
    assert_eq!(next, Step::Done(Outcome::OutOfTime(vec![stop(2)])));
    assert_eq!(chain.withdraw(at(5 * SECOND)), None, "the chain is over");
    assert_eq!(chain.expire(at(5 * SECOND)), None);
}

#[test]
fn chains_are_capped() {
    let max = Limit::InterceptorsPerChain.max();
    let (mut chain, _) = Chain::begin(stops(max + 3), at(0), at(0));
    let mut asked = 1;
    for n in 0..max + 3 {
        match chain.answer(n, Verdict::Pass, at(0)) {
            Some(Step::Ask { .. }) => asked += 1,
            Some(Step::Done(_)) | None => break,
        }
    }
    assert_eq!(asked, max);
}

#[test]
fn three_timeouts_in_a_row_stop_an_interceptor_being_asked() {
    let mut strikes = Strikes::default();
    let hung = stop(0);
    let healthy = Stop {
        interceptor: "acme.m0.other".to_owned(),
        ..stop(0)
    };
    assert!(!strikes.timed_out(&hung, at(0), at(1000)));
    strikes.answered(&hung);
    for n in 1..=STRIKES {
        let asked = at(u64::from(n) * 2000);
        assert_eq!(
            strikes.timed_out(&hung, asked, at(u64::from(n) * 2000 + 1000)),
            n == STRIKES
        );
        strikes.answered(&healthy);
    }
    assert!(
        strikes.suspended(&hung),
        "another interceptor's answers do not clear it"
    );
    assert!(!strikes.suspended(&healthy));
    strikes.answered(&hung);
    assert!(
        strikes.suspended(&hung),
        "a late answer does not bring it back"
    );
    let asked = at(u64::from(STRIKES) * 2000 + 1000);
    assert!(
        !strikes.timed_out(&hung, asked, at(99_000)),
        "it is suspended once only"
    );
    strikes.forget(&hung);
    assert!(!strikes.suspended(&hung));
}

/// What happens at one tick of a chain: an answer from the one asked, or time passing.
#[derive(Clone, Debug)]
enum Event {
    Pass(u64),
    Block(u64),
    Wait(u64),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        (0..1500_u64).prop_map(Event::Pass),
        (0..1500_u64).prop_map(Event::Block),
        (0..1500_u64).prop_map(Event::Wait),
    ]
}

proptest! {
    #[test]
    fn every_chain_ends_within_its_budget(count in 0..12_usize, waited in 0..4000_u64, events in proptest::collection::vec(event(), 0..40)) {
        let arrived = at(0);
        let budget_ends = arrived.saturating_add(CHAIN_BUDGET);
        let mut now = at(waited);
        let (mut chain, mut step) = Chain::begin(stops(count), arrived, now);
        let mut asked = 0;
        for event in events {
            let Step::Ask { at: position, deadline, .. } = step.clone() else { break };
            asked += 1;
            prop_assert!(deadline <= budget_ends && deadline <= now.saturating_add(STOP_TIMEOUT));
            prop_assert!(position < count.min(Limit::InterceptorsPerChain.max()));
            let (millis, verdict) = match event {
                Event::Pass(millis) => (millis, Some(Verdict::Pass)),
                Event::Block(millis) => (millis, Some(Verdict::Block("no".to_owned()))),
                Event::Wait(millis) => (millis, None),
            };
            now = now.saturating_add(Duration::from_millis(millis));
            let next = match verdict {
                Some(verdict) if now < deadline => chain.answer(position, verdict, now),
                _ => chain.expire(now).map(|expired| expired.next),
            };
            if let Some(next) = next {
                step = next;
            }
        }
        prop_assert!(asked <= Limit::InterceptorsPerChain.max());
        // Once the budget is spent, the next tick ends whatever is left.
        if let Step::Ask { .. } = step {
            let late = budget_ends.max(now);
            let last = chain.expire(late).unwrap();
            let over = matches!(last.next, Step::Done(Outcome::Deliver | Outcome::OutOfTime(_)));
            prop_assert!(over, "{:?}", last.next);
        }
    }
}
