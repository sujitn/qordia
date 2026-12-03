//! Whatever happens, in any order, the session keeps its promises.

use core::time::Duration;
use std::collections::BTreeSet;

use proptest::prelude::*;
use qordia_auth::{Action, AuthError, ExchangeId, IdpAnswer, IdpError, IdpRequest, Input};
use qordia_types::session_v1::SessionState;
use serde_json::json;
use url::Url;

use crate::support::{Desk, authorization, claims, desk, field, redeemed, redirected, refreshed};

#[derive(Clone, Copy, Debug)]
enum Step {
    SignIn,
    GiveUp,
    SignOut,
    Ask(&'static str),
    Wait {
        idle: u64,
        minutes: u64,
    },
    /// The browser comes back.
    Redirect,
    /// The provider answers the request that has waited longest, one way or another.
    Answer(Outcome),
}

#[derive(Clone, Copy, Debug)]
enum Outcome {
    Good,
    /// Good, with a new refresh token that replaces the old one.
    Rotated,
    Ended,
    Unreachable,
    Refused,
}

fn step() -> impl Strategy<Value = Step> {
    use Outcome::{Ended, Good, Refused, Rotated, Unreachable};
    let outcome = prop_oneof![
        4 => Just(Good),
        4 => Just(Rotated),
        1 => Just(Ended),
        1 => Just(Unreachable),
        1 => Just(Refused),
    ];
    prop_oneof![
        2 => Just(Step::SignIn),
        1 => Just(Step::GiveUp),
        1 => Just(Step::SignOut),
        4 => prop_oneof![Just("trades"), Just("openid")].prop_map(Step::Ask),
        2 => (0u64..6, prop_oneof![Just(0), 1u64..30]).prop_map(|(idle, minutes)| Step::Wait { idle, minutes }),
        4 => Just(Step::Redirect),
        8 => outcome.prop_map(Step::Answer),
    ]
}

/// The provider and everyone who waits, with what they have seen.
#[derive(Default)]
struct World {
    open: Vec<(ExchangeId, IdpRequest)>,
    page: Option<Url>,
    issued: u32,
    /// The refresh tokens that work.
    good: BTreeSet<String>,
    asked: u32,
    answered: BTreeSet<u32>,
    stored: bool,
}

impl World {
    /// Does what the broker wants, and checks it.
    fn run(&mut self, desk: &mut Desk) {
        for action in desk.take() {
            match action {
                Action::Send(id, request) => {
                    self.check_sent(&request);
                    self.open.push((id, request));
                }
                Action::Revoke(token) => {
                    self.good.remove(token.expose());
                }
                Action::Open(page) => self.page = Some(page),
                Action::Save(_) => self.stored = true,
                Action::Clear => self.stored = false,
                Action::Stop => {}
                Action::Reply(to, answer) => {
                    assert!(self.answered.insert(to), "{to} is answered twice");
                    let active = desk.broker.state() == SessionState::Active;
                    let late = !active && matches!(answer, Ok(Some(_)));
                    assert!(!late, "{to} gets a token after the session ended");
                }
            }
        }
    }

    /// A refresh token is sent while it works, and not while it is on its way already.
    fn check_sent(&self, request: &IdpRequest) {
        let token = |request: &IdpRequest| match request {
            IdpRequest::Refresh { token, .. } => Some(token.expose().to_owned()),
            _ => None,
        };
        if let Some(sent) = token(request) {
            let on_its_way = self
                .open
                .iter()
                .any(|(_, r)| token(r).as_ref() == Some(&sent));
            assert!(self.good.contains(&sent) && !on_its_way, "{sent} again");
        }
    }

    fn issue(&mut self) -> String {
        self.issued += 1;
        let token = format!("r{}", self.issued);
        self.good.insert(token.clone());
        token
    }

    fn answer(&mut self, desk: &mut Desk, outcome: Outcome) {
        if self.open.is_empty() {
            return;
        }
        let (id, request) = self.open.remove(0);
        let answer = match (outcome, request) {
            (Outcome::Ended, _) => Err(IdpError::Ended("over".to_owned())),
            (Outcome::Unreachable, _) => Err(IdpError::Unreachable("offline".to_owned())),
            (Outcome::Refused, _) => Err(IdpError::Refused("no".to_owned())),
            (_, IdpRequest::Discover) => Ok(IdpAnswer::Discovered(authorization())),
            (_, IdpRequest::Redeem { .. }) => {
                let page = self.page.clone().unwrap();
                let token = self.issue();
                Ok(redeemed(claims(&page, desk.now, &json!({})), &token))
            }
            (_, IdpRequest::Refresh { token, .. }) if !self.good.contains(token.expose()) => {
                Err(IdpError::Ended("revoked".to_owned()))
            }
            (Outcome::Rotated, IdpRequest::Refresh { token, .. }) => {
                self.good.remove(token.expose());
                let next = self.issue();
                Ok(refreshed("access", Some(&next)))
            }
            (Outcome::Good, IdpRequest::Refresh { .. }) => Ok(refreshed("access", None)),
        };
        desk.report(id, answer);
    }

    fn step(&mut self, desk: &mut Desk, step: Step) {
        match step {
            Step::SignIn => {
                self.asked += 1;
                desk.begin_sign_in(self.asked);
            }
            Step::GiveUp => desk.give(Input::GiveUp(AuthError::Cancelled)),
            Step::SignOut => desk.give(Input::SignOut),
            Step::Ask(scope) => {
                self.asked += 1;
                desk.ask(scope, self.asked);
            }
            Step::Wait { idle, minutes } => {
                // The adapter answers within a minute, whatever the provider does.
                while minutes > 0 && !self.open.is_empty() {
                    self.answer(desk, Outcome::Unreachable);
                    self.run(desk);
                }
                desk.now = desk.now.saturating_add(Duration::from_mins(minutes));
                desk.give(Input::Tick(Duration::from_mins(idle)));
            }
            Step::Redirect => {
                if let Some(page) = &self.page {
                    desk.give(redirected(&field(page, "state"), "code=c"));
                }
            }
            Step::Answer(outcome) => self.answer(desk, outcome),
        }
        self.run(desk);
    }
}

proptest! {
    // Miri runs each case some thousand times slower.
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 2 } else { 512 }))]

    /// Besides what each step checks: once the user signs out, everyone who waited has had one
    /// answer, nothing is stored, and no refresh token works once the provider has caught up.
    #[test]
    fn a_session_keeps_its_promises(
        policy in prop_oneof![Just(json!({})), Just(json!({ "idleMinutes": 5, "maxMinutes": 60 }))],
        steps in prop::collection::vec(step(), 1..60),
    ) {
        let mut desk = desk(&policy);
        let mut world = World::default();
        for step in steps {
            world.step(&mut desk, step);
        }
        world.step(&mut desk, Step::SignOut);
        prop_assert_eq!(u32::try_from(world.answered.len()).unwrap(), world.asked);
        prop_assert!(!world.stored);
        while !world.open.is_empty() {
            world.step(&mut desk, Step::Answer(Outcome::Rotated));
        }
        prop_assert_eq!(world.good, BTreeSet::new());
    }
}
