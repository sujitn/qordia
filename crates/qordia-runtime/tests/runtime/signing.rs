//! Signing the user in, as the sign-in page and the provider do.

use std::time::Duration;

use qordia_auth::fakes::reports;
use qordia_permissions::Command;
use qordia_runtime::Caller;
use qordia_windows::WindowSpec;
use qordia_windows::fakes::Request;
use serde_json::json;

use crate::support::{Answered, Desk, desk_with_sign_in};

/// The sign-in page calls `command`.
pub(crate) fn sign_in_page(desk: &Desk, command: Command) -> Answered {
    desk.call_as(&Caller::SignIn, command, &json!({}))
}

/// The provider and the browser do once what they were asked.
pub(crate) fn respond(desk: &Desk) {
    let auth = desk.runtime.manifest().auth().unwrap();
    let now = desk.clock.advance(Duration::ZERO);
    for report in reports(auth, desk.user.get(), &desk.idp, &desk.browser, now) {
        desk.runtime.on_auth_report(report);
    }
}

/// Signs the user in, and returns the answer the sign-in page got.
pub(crate) fn sign_in(desk: &Desk) -> Answered {
    let answer = sign_in_page(desk, Command::SignIn);
    // The sign-in page's address, the page itself, and the code.
    for _ in 0..3 {
        respond(desk);
    }
    answer
}

/// A desk where alice has signed in, with her start workspace open.
pub(crate) fn signed_in() -> Desk {
    let desk = desk_with_sign_in();
    signed_in_on(&desk);
    desk
}

/// Starts `desk` and signs alice in, then opens every window it asks for. Returns those.
pub(crate) fn signed_in_on(desk: &Desk) -> Vec<WindowSpec> {
    desk.runtime.start();
    sign_in(desk);
    let mut opened = Vec::new();
    for request in desk.host.take() {
        if let Request::Open(spec) = request {
            desk.opened(&spec.instance);
            opened.push(spec);
        }
    }
    desk.events.take();
    opened
}
