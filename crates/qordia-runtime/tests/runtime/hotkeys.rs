//! The desk's hotkeys: the system gives them to the desk only while one of its windows has the
//! keyboard, and a press runs the command for the user.

use qordia_core::InstanceId;
use qordia_manifest::Hotkey;
use qordia_permissions::Command;
use qordia_windows::HostEvent;
use serde_json::{Value, json};

use crate::choosing::{heard_by, signed_in_with, started, window};
use crate::commands::{audit, handle, told};
use crate::support::Desk;

/// Both modules' hotkeys, in the desk's order.
const BOTH: [[&str; 2]; 1] = [["Ctrl+Space", "Ctrl+Shift+A"]];
/// No hotkeys.
const NONE: [[&str; 0]; 1] = [[]];
/// No change.
const SAME: [[&str; 0]; 0] = [];

/// A module whose command has a hotkey and is in the tray.
fn launcher() -> Value {
    json!({"id": "acme.launcher", "version": "1.0.0", "engine": "*", "title": "Launcher",
        "main": "index.js", "contributes": {"commands": [{"id": "acme.launcher.show",
            "title": "Show the launcher", "hotkey": "Ctrl+Space", "tray": true}]}})
}

fn focus(desk: &Desk, instance: &InstanceId, focused: bool) {
    let event = HostEvent::Focused {
        instance: instance.clone(),
        focused,
    };
    desk.runtime.on_host_event(&event).unwrap();
}

fn hotkey(raw: &str) -> Hotkey {
    Hotkey::parse(raw, "hotkey").unwrap()
}

#[test]
fn the_desk_has_its_hotkeys_only_while_one_of_its_windows_has_the_keyboard() {
    // The windows of the start workspace open with the keyboard, the chart's last.
    let (desk, opened) = started(&[launcher(), audit()]);
    assert_eq!(desk.hotkeys.take(), BOTH);
    let (blotter, chart) = (window(&opened, "blotter"), window(&opened, "chart"));
    // The keyboard moves to another desk window, which the host may report before or after.
    focus(&desk, &blotter, true);
    focus(&desk, &chart, false);
    focus(&desk, &chart, true);
    focus(&desk, &blotter, false);
    assert_eq!(desk.hotkeys.take(), SAME);
    focus(&desk, &chart, false);
    assert_eq!(desk.hotkeys.take(), NONE);
    focus(&desk, &blotter, false);
    assert_eq!(desk.hotkeys.take(), SAME);
    focus(&desk, &blotter, true);
    assert_eq!(desk.hotkeys.take(), BOTH);
}

#[test]
fn a_window_that_hides_or_closes_takes_the_keyboard_with_it() {
    let (desk, opened) = started(&[launcher(), audit()]);
    assert_eq!(desk.hotkeys.take(), BOTH);
    let launcher = window(&opened, "acme.launcher");
    // A module's window has the keyboard only while its module shows it.
    focus(&desk, &launcher, true);
    assert_eq!(desk.hotkeys.take(), NONE);
    let show = json!({ "shown": true });
    desk.call_module(&launcher, Command::ShowWindow, &show).ok();
    focus(&desk, &launcher, true);
    assert_eq!(desk.hotkeys.take(), BOTH);
    desk.call_module(&launcher, Command::CloseWindow, &json!({}))
        .ok();
    assert_eq!(desk.hotkeys.take(), NONE);
    focus(&desk, &launcher, false);
    assert_eq!(desk.hotkeys.take(), SAME);

    let chart = window(&opened, "chart");
    focus(&desk, &chart, true);
    assert_eq!(desk.hotkeys.take(), BOTH);
    desk.runtime
        .on_host_event(&HostEvent::Closed(chart))
        .unwrap();
    assert_eq!(desk.hotkeys.take(), NONE);
}

#[test]
fn the_desk_gives_its_hotkeys_back_as_it_locks_and_waits_for_the_keyboard_after() {
    let (desk, opened) = signed_in_with(&[launcher()]);
    let chart = window(&opened, "chart");
    assert_eq!(desk.hotkeys.take(), [["Ctrl+Space"]]);
    desk.idle();
    assert_eq!(desk.hotkeys.take(), NONE);
    // A window the host says has the keyboard while the desk is locked does not keep it.
    focus(&desk, &chart, true);
    desk.come_back();
    focus(&desk, &window(&opened, "blotter"), false);
    assert_eq!(desk.hotkeys.take(), SAME);
    focus(&desk, &chart, true);
    assert_eq!(desk.hotkeys.take(), [["Ctrl+Space"]]);
    desk.runtime.sign_out();
    assert_eq!(desk.hotkeys.take(), NONE);
}

#[test]
fn a_hotkey_runs_its_command_for_the_user() {
    let (desk, opened) = signed_in_with(&[launcher(), audit()]);
    let page = window(&opened, "acme.launcher");
    handle(&desk, &page, "acme.launcher.show", true).ok();
    desk.runtime.press(&hotkey("Ctrl+Space"));
    assert_eq!(heard_by(&desk, &page), [told("acme.launcher.show")]);
    // A key no command has is only logged; one whose page does not handle it says why.
    desk.runtime.press(&hotkey("Ctrl+K"));
    assert_eq!(desk.notifier.take(), []);
    desk.runtime.press(&hotkey("ctrl+shift+a"));
    assert_eq!(desk.notifier.take()[0].0, "Show audit log");
    // The system may give the desk a key just after the keyboard has left it.
    focus(&desk, &window(&opened, "chart"), false);
    desk.runtime.press(&hotkey("Ctrl+Space"));
    assert_eq!(heard_by(&desk, &page), Vec::<Value>::new());
}
