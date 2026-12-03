//! Signing in and out, and what that does to the desk.

use core::time::Duration;

use qordia_auth::SecretStore;
use qordia_auth::fakes::reports;
use qordia_permissions::Command;
use qordia_runtime::Caller;
use qordia_types::ErrorCode;
use qordia_windows::fakes::Request;
use serde_json::{Value, json};

use crate::support::{Answered, Desk, app, desk, desk_with_sign_in};

/// The launcher's page calls `command`.
fn launcher(desk: &Desk, command: Command) -> Answered {
    desk.call_as(&Caller::Launcher, command, &json!({}))
}

/// The provider and the browser do once what they were asked.
fn respond(desk: &Desk) {
    let auth = desk.runtime.manifest().auth().unwrap();
    let now = desk.clock.advance(Duration::ZERO);
    for report in reports(auth, &desk.idp, &desk.browser, now) {
        desk.runtime.on_auth_report(report);
    }
}

/// Signs alice in, and returns the answer the launcher got.
fn sign_in(desk: &Desk) -> Answered {
    let answer = launcher(desk, Command::SignIn);
    // The sign-in page's address, the page itself, and the code.
    for _ in 0..3 {
        respond(desk);
    }
    answer
}

/// A desk where alice has signed in, with her start workspace open.
fn signed_in() -> Desk {
    let desk = desk_with_sign_in();
    desk.runtime.start();
    sign_in(&desk);
    for request in desk.host.take() {
        if let Request::Open(spec) = request {
            desk.opened(&spec.instance);
        }
    }
    desk.events.take();
    desk
}

#[test]
fn apps_open_once_the_user_has_signed_in() {
    let desk = desk_with_sign_in();
    desk.runtime.start();
    let sign_in_page = [Request::ShowApps(false), Request::ShowLauncher(true)];
    assert_eq!(desk.host.take(), sign_in_page);
    assert_eq!(launcher(&desk, Command::GetSession).ok(), "signedOut");
    let early = desk.runtime.launch_app(&app("chart")).unwrap_err();
    assert_eq!(early.to_string(), "nobody is signed in to the desk");

    assert_eq!(sign_in(&desk).ok(), Value::Null);
    let requests = desk.host.take();
    let [
        Request::ShowApps(true),
        Request::Open(_),
        Request::Open(_),
        Request::ShowLauncher(false),
    ] = &requests[..]
    else {
        panic!("{requests:?}")
    };
    assert_eq!(launcher(&desk, Command::GetSession).ok(), "active");
}

#[test]
fn a_desk_without_sign_in_is_active_from_the_start() {
    let desk = desk();
    desk.runtime.start();
    assert_eq!(launcher(&desk, Command::GetSession).ok(), "active");
    let opened = desk.host.take();
    let keys = opened.iter().filter_map(|request| match request {
        Request::Open(spec) => Some(spec.key.as_str()),
        _ => None,
    });
    assert_eq!(keys.collect::<Vec<_>>(), ["blotter", "chart"]);
    let chart = desk.open("chart");
    let denied = desk.call(&chart, Command::GetUser, &json!({})).error();
    assert_eq!(denied.0, ErrorCode::NotFound);
    assert_eq!(
        launcher(&desk, Command::SignIn).error().0,
        ErrorCode::NotFound
    );
    let token = desk.call(&chart, Command::GetToken, &json!({ "scopes": ["trades"] }));
    assert_eq!(token.error().0, ErrorCode::PermissionDenied);
}

#[test]
fn an_app_gets_tokens_for_the_scopes_it_declares() {
    let desk = signed_in();
    let chart = desk.open("chart");
    let ask = |scope| desk.call(&chart, Command::GetToken, &json!({ "scopes": [scope] }));
    let token = ask("trades");
    respond(&desk);
    assert_eq!(token.ok(), "access-token offline_access openid trades");
    let (code, why) = ask("admin").error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    assert_eq!(
        why,
        "app `chart` needs the `admin` scope in the desk's manifest"
    );
    assert_eq!(desk.idp.take().len(), 0, "the provider hears nothing of it");
    let user = desk.call(&chart, Command::GetUser, &json!({}));
    assert_eq!(user.ok(), json!({ "id": "alice" }));
}

#[test]
fn a_locked_desk_shows_only_the_launcher() {
    let desk = signed_in();
    let chart = desk.open("chart");
    desk.host.take();
    desk.events.take();
    desk.clock.advance(Duration::from_mins(15));
    desk.presence.set(Duration::from_mins(15));
    desk.runtime.tick();
    let hidden = [Request::ShowApps(false), Request::ShowLauncher(true)];
    assert_eq!(desk.host.take(), hidden);
    assert_eq!(desk.event_types(), ["session.changed"]);
    assert_eq!(launcher(&desk, Command::GetSession).ok(), "locked");

    // No app can open a window or bring one back.
    let id = json!({ "instanceId": chart.to_string(), "appId": "ladder" });
    for command in [Command::FocusWindow, Command::LaunchApp] {
        let refused = desk.call(&chart, command, &id).error();
        assert_eq!(refused.0, ErrorCode::Unauthenticated, "{command:?}");
    }
    desk.presence.set(Duration::ZERO);
    desk.runtime.tick();
    sign_in(&desk);
    let back = [Request::ShowApps(true), Request::ShowLauncher(false)];
    assert_eq!(desk.host.take(), back);
}

#[test]
fn signing_out_tells_every_app_and_then_closes_it() {
    let desk = signed_in();
    let instances = desk
        .runtime
        .manifest()
        .start_workspace()
        .unwrap()
        .apps
        .len();
    launcher(&desk, Command::SignOut);
    let events = desk.events.take();
    let [(_, audience)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(audience.len(), instances);
    assert_eq!(desk.idp.take_revoked().len(), 1);
    desk.host.take();
    desk.clock.advance(Duration::from_millis(999));
    desk.runtime.tick();
    assert_eq!(desk.host.take(), []);
    desk.clock.advance(Duration::from_millis(1));
    desk.runtime.tick();
    let closed = audience.iter().cloned().map(Request::Close);
    assert_eq!(desk.host.take(), closed.collect::<Vec<_>>());
}

#[test]
fn a_new_session_starts_without_the_windows_of_the_last() {
    let desk = signed_in();
    let chart = desk.open("chart");
    launcher(&desk, Command::SignOut);
    desk.host.take();
    sign_in(&desk);
    let requests = desk.host.take();
    // They close before the rest are shown.
    assert!(requests[..3].contains(&Request::Close(chart)));
    assert!(matches!(
        requests[3..],
        [
            Request::ShowApps(true),
            Request::Open(_),
            Request::Open(_),
            Request::ShowLauncher(false),
        ]
    ));
}

#[test]
fn a_window_that_opens_after_its_session_closes() {
    let desk = signed_in();
    let late = desk.runtime.launch_app(&app("chart")).unwrap();
    launcher(&desk, Command::SignOut);
    sign_in(&desk);
    desk.host.take();
    desk.opened(&late);
    assert_eq!(desk.host.take(), [Request::Close(late)]);
    desk.open("chart");
    assert!(matches!(desk.host.take()[..], [Request::Open(_)]));
}

#[test]
fn a_session_the_secret_store_does_not_forget_goes_later() {
    let desk = signed_in();
    let entry = format!(
        "{} https://login.acme.example desk",
        desk.runtime.manifest().desk_id()
    );
    desk.secrets.save(&entry, &"r1".to_owned().into()).unwrap();
    desk.secrets.stick(true);
    launcher(&desk, Command::SignOut);
    desk.runtime.tick();
    assert!(desk.secrets.load(&entry).unwrap().is_some());
    desk.secrets.stick(false);
    desk.runtime.tick();
    assert!(desk.secrets.load(&entry).unwrap().is_none());
}

#[test]
fn a_sign_in_that_ends_early_says_why() {
    let desk = desk_with_sign_in();
    desk.runtime.start();
    let cancelled = launcher(&desk, Command::SignIn);
    launcher(&desk, Command::CancelSignIn);
    assert_eq!(cancelled.error().1, "the sign-in was cancelled");
    desk.browser.refuse();
    let no_browser = launcher(&desk, Command::SignIn);
    respond(&desk);
    assert_eq!(no_browser.error().0, ErrorCode::Unavailable);
    desk.entropy.dry_up();
    let no_secrets = launcher(&desk, Command::SignIn);
    assert_eq!(no_secrets.error().0, ErrorCode::Unavailable);
}
