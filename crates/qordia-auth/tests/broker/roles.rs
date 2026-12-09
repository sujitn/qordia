//! The roles a desk grants from the provider's ID token.

use std::collections::BTreeSet;

use qordia_auth::{Input, Missing};
use qordia_types::session_v1::SessionState;
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::{Value, json};

use crate::support::{Desk, NOW, desk, desk_granting, kept, revoked};

fn grants() -> Value {
    json!({ "grants": { "trader": ["g1", "Traders"], "risk": ["g2"], "ops": ["g3"] } })
}

/// Signs the user in to `desk` with the ID token changed by `change`, and returns what was kept.
fn signed_in(desk: &mut Desk, change: &Value) -> Option<SecretString> {
    desk.sign_in_with(change, "r1");
    kept(&desk.actions).remove(0)
}

fn roles(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_user_gets_each_role_one_of_their_values_grants() {
    for (claims, granted) in [
        (
            json!({ "groups": ["g2", "Traders", "elsewhere"] }),
            &["risk", "trader"][..],
        ),
        // Some providers send one value as a string.
        (json!({ "groups": "g3" }), &["ops"]),
        (json!({ "groups": ["G1", 7] }), &[]),
    ] {
        let mut desk = desk_granting(&grants());
        signed_in(&mut desk, &claims);
        assert_eq!(desk.broker.roles(), Some(&roles(granted)), "{claims}");
        assert_eq!(desk.broker.missing_roles(), None);
    }
    let mut desk = desk_granting(&json!({ "claim": "roles", "grants": { "ops": ["Ops.Write"] } }));
    signed_in(
        &mut desk,
        &json!({ "roles": ["Ops.Write"], "groups": ["g1"] }),
    );
    assert_eq!(desk.broker.roles(), Some(&roles(&["ops"])));
}

#[test]
fn a_claim_that_is_missing_or_sent_elsewhere_grants_nothing_and_says_why() {
    // As Entra ID sends for a user in more than 200 groups.
    let elsewhere = json!({
        "_claim_names": { "groups": "src1" },
        "_claim_sources": { "src1": { "endpoint": "https://graph.example/getMemberObjects" } },
    });
    for (claims, missing) in [
        (json!({}), Missing::Absent),
        (elsewhere, Missing::Elsewhere),
    ] {
        let mut desk = desk_granting(&grants());
        signed_in(&mut desk, &claims);
        assert_eq!(desk.broker.state(), SessionState::Active);
        assert_eq!(desk.broker.roles(), Some(&BTreeSet::new()));
        assert_eq!(desk.broker.missing_roles(), Some(missing));
    }
}

#[test]
fn a_kept_session_keeps_its_roles_while_the_desk_grants_the_same() {
    let mut first = desk_granting(&grants());
    let stored = signed_in(&mut first, &json!({ "groups": ["g1", "g3"] }));
    // Each by where it is among the desk's roles: ops, risk, trader.
    let session: Value = serde_json::from_str(stored.as_ref().unwrap().expose_secret()).unwrap();
    assert_eq!(session["roles"], json!([0, 2]));

    let mut second = desk_granting(&grants());
    second.give(Input::Start(stored.clone()));
    assert_eq!(second.broker.state(), SessionState::Active);
    assert_eq!(second.broker.roles(), Some(&roles(&["ops", "trader"])));
    assert_eq!(second.broker.missing_roles(), None);

    let mut more = grants();
    more["grants"]["trader"] = json!(["g1", "Traders", "g4"]);
    let other_claim = json!({ "claim": "roles", "grants": grants()["grants"] });
    for changed in [more, other_claim] {
        let mut third = desk_granting(&changed);
        third.give(Input::Start(stored.clone()));
        assert_eq!(third.broker.state(), SessionState::SignedOut, "{changed}");
        assert_eq!(revoked(&third.actions), ["r1"]);
    }
}

#[test]
fn a_session_kept_by_a_desk_without_roles_goes_on_there_only() {
    // As a desk that grants no roles kept it: its fingerprint is the hash of its scopes alone.
    let kept = json!({
        "user": { "id": "alice" }, "since": NOW.as_millis(), "heard": NOW.as_millis(),
        "scopes": "hkPMNGoqBNaMTrZZfUnNrBI4Y8RmlRcsVMvSb1R9YkY", "refresh": "r1",
    });
    let mut desk = desk(&json!({}));
    desk.give(Input::Start(Some(kept.to_string().into())));
    assert_eq!(desk.broker.state(), SessionState::Active);
    assert_eq!(desk.broker.roles(), Some(&BTreeSet::new()));
    // A desk that now grants roles signs the user in again, to work them out.
    let mut granting = desk_granting(&grants());
    granting.give(Input::Start(Some(kept.to_string().into())));
    assert_eq!(granting.broker.state(), SessionState::SignedOut);
}
