//! A module's window keeps the strip along an edge of the screen its page asks for only while it
//! shows.

use core::num::NonZeroU64;

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use qordia_types::reserved_edge_v1::{Edge, ReservedEdge};
use qordia_windows::fakes::{Request, monitor};
use qordia_windows::{Area, HostEvent, Monitor, Size, Strip};
use serde_json::{Value, json};

use crate::choosing::{signed_in_with, window};
use crate::layouts::move_to;
use crate::support::Desk;

/// A desk where alice has signed in, with a dock that may keep a strip: the desk, and the dock's
/// window, hidden.
fn signed_in() -> (Desk, InstanceId) {
    let dock = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js", "permissions": ["screen.reserve"]});
    let (desk, opened) = signed_in_with(&[dock]);
    desk.host.take();
    (desk, window(&opened, "acme.dock"))
}

/// The left edge, 56 pixels deep.
pub(crate) fn left() -> ReservedEdge {
    ReservedEdge {
        edge: Edge::Left,
        thickness: NonZeroU64::new(56).unwrap(),
    }
}

/// The strip of [`left`].
pub(crate) fn strip() -> Strip {
    Strip::try_from(left()).unwrap()
}

/// What the desk asked the host to keep, give back, show or hide since the last look.
pub(crate) fn asked(desk: &Desk) -> Vec<Request> {
    let requests = desk.host.take().into_iter();
    let asked = requests.filter(|r| matches!(r, Request::Reserve(..) | Request::Show(..)));
    asked.collect()
}

/// The page of `me` asks to keep `reserved`, and hears whether the desk keeps strips.
pub(crate) fn reserve(desk: &Desk, me: &InstanceId, reserved: Option<&ReservedEdge>) -> Value {
    let args = json!({ "reserved": reserved });
    desk.call_module(me, Command::ReserveEdge, &args).ok()
}

pub(crate) fn show(desk: &Desk, me: &InstanceId, shown: bool) {
    let args = json!({ "shown": shown });
    desk.call_module(me, Command::ShowWindow, &args).ok();
}

#[test]
fn a_module_window_keeps_its_strip_only_while_it_shows() {
    let (desk, dock) = signed_in();
    let strip = strip();
    let (kept, given_back) = (
        Request::Reserve(dock.clone(), Some(strip)),
        Request::Reserve(dock.clone(), None),
    );
    let (shown, hidden) = (
        Request::Show(dock.clone(), true),
        Request::Show(dock.clone(), false),
    );
    // Hidden, it only notes the strip. This host keeps none, as off Windows.
    assert_eq!(reserve(&desk, &dock, Some(&left())), json!(false));
    assert_eq!(asked(&desk), []);
    show(&desk, &dock, true);
    assert_eq!(asked(&desk), [shown.clone(), kept.clone()]);
    show(&desk, &dock, false);
    assert_eq!(asked(&desk), [hidden.clone(), given_back.clone()]);
    show(&desk, &dock, true);
    assert_eq!(asked(&desk), [shown.clone(), kept.clone()]);

    // Locking the desk hides it, and signing in again shows it.
    desk.idle();
    assert_eq!(asked(&desk), [hidden.clone(), given_back.clone()]);
    desk.come_back();
    assert_eq!(asked(&desk), [shown.clone(), kept]);

    // Once given back, it keeps nothing as it hides and shows.
    assert_eq!(reserve(&desk, &dock, None), json!(false));
    assert_eq!(asked(&desk), core::slice::from_ref(&given_back));
    show(&desk, &dock, false);
    show(&desk, &dock, true);
    assert_eq!(asked(&desk), [hidden, shown]);

    // A page that leaves gives its strip back, and the next asks again if it wants one.
    reserve(&desk, &dock, Some(&left()));
    desk.host.take();
    desk.runtime.page_left(&dock);
    assert_eq!(asked(&desk), [given_back]);
}

#[test]
fn a_module_sees_the_work_area_as_it_is_now() {
    let (desk, dock) = signed_in();
    reserve(&desk, &dock, Some(&left()));
    show(&desk, &dock, true);
    let work_x = || {
        desk.call_module(&dock, Command::ListMonitors, &json!({}))
            .ok()[0]["work"]["x"]
            .clone()
    };
    desk.host.plug(vec![keeping_left()]);
    desk.runtime.tick();
    // The shell has given the strip back, between the desk's ticks, as the page hears it.
    desk.host.plug(vec![monitor()]);
    assert_eq!(work_x(), json!(0));
    // A host that cannot tell leaves the module the monitors seen last, as the desk ticks too.
    desk.host.plug(vec![]);
    assert_eq!(work_x(), json!(0));
    desk.runtime.tick();
    assert_eq!(work_x(), json!(0));
}

/// The primary monitor with the strip `left` keeps out of its work area.
pub(crate) fn keeping_left() -> Monitor {
    Monitor {
        work: Area {
            x: 56,
            width: 1864,
            ..monitor().area
        },
        ..monitor()
    }
}

#[test]
fn a_shown_window_keeps_its_strip_again_once_the_monitors_settle_after_a_change() {
    let (desk, dock) = signed_in();
    reserve(&desk, &dock, Some(&left()));
    show(&desk, &dock, true);
    let kept = Request::Reserve(dock.clone(), Some(strip()));
    // What the desk asks the host to keep as the monitors change to `monitors` and settle, and
    // as it ticks on.
    let after = |monitors: Monitor| {
        desk.host.take();
        desk.host.plug(vec![monitors]);
        desk.runtime.tick();
        let first = asked(&desk);
        desk.runtime.tick();
        let settled = asked(&desk);
        (0..3).for_each(|_| desk.runtime.tick());
        (first, settled, asked(&desk))
    };
    // The shell grants the strip, as the window first keeps it.
    assert_eq!(after(keeping_left()), (vec![], vec![kept.clone()], vec![]));
    // The shell forgets it, as when Explorer restarts, and grants it once more.
    assert_eq!(after(monitor()), (vec![], vec![kept.clone()], vec![]));
    assert_eq!(after(keeping_left()), (vec![], vec![kept], vec![]));
    // A hidden window keeps none.
    show(&desk, &dock, false);
    assert_eq!(after(monitor()), (vec![], vec![], vec![]));
}

#[test]
fn a_window_under_a_new_strip_comes_back_a_whole_tick_later_unless_maximised() {
    let (desk, dock) = signed_in();
    show(&desk, &dock, true);
    let blotter = desk.open("blotter");
    move_to(&desk, &blotter, 100, 0);
    let chart = desk.open("chart");
    move_to(&desk, &chart, -8, -8);
    let maximised = HostEvent::Resized {
        instance: chart.clone(),
        size: Size::DEFAULT,
        maximised: true,
    };
    desk.runtime.on_host_event(&maximised).unwrap();
    desk.runtime.tick();
    desk.runtime.tick();
    desk.host.take();
    let under = Monitor {
        work: Area {
            y: 56,
            height: 1024,
            ..monitor().area
        },
        ..monitor()
    };
    // The shell has granted the dock a strip along the top, over both title bars.
    desk.host.plug(vec![under]);
    let top = ReservedEdge {
        edge: Edge::Top,
        ..left()
    };
    reserve(&desk, &dock, Some(&top));
    let moved = || {
        let requests = desk.host.take().into_iter();
        let moved = requests.filter_map(|request| match request {
            Request::Move(instance, _) => Some(instance),
            _ => None,
        });
        moved.collect::<Vec<_>>()
    };
    desk.host.take();
    desk.runtime.tick();
    assert_eq!(moved(), [], "the window system may move them first");
    desk.runtime.tick();
    assert_eq!(
        moved(),
        [blotter],
        "a maximised window is the system's to place"
    );
}

#[test]
fn a_strip_deeper_than_the_limit_is_refused() {
    let (desk, dock) = signed_in();
    let deep = json!({"reserved": {"edge": "top", "thickness": 401}});
    let refused = desk.call_module(&dock, Command::ReserveEdge, &deep).error();
    let why = "a strip 401 pixels deep is deeper than 400".to_owned();
    assert_eq!(refused, (ErrorCode::InvalidInput, why));
    assert_eq!(asked(&desk), []);
}
