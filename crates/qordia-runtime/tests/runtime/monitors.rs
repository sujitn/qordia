//! Modules hear that the monitors changed once the change settles.

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_windows::fakes::monitor;
use serde_json::json;

use crate::choosing::{signed_in_with, window};
use crate::edges::keeping_left;
use crate::support::Desk;

/// A desk where alice has signed in, with a module and the apps of its start workspace: the
/// desk, and the module's window.
fn with_module() -> (Desk, InstanceId) {
    let module = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js"});
    let (desk, opened) = signed_in_with(&[module]);
    (desk, window(&opened, "acme.dock"))
}

/// Lets the desk tick `times` times, and answers who was told the monitors changed meanwhile,
/// each time they were.
fn ticks(desk: &Desk, times: usize) -> Vec<Vec<InstanceId>> {
    (0..times).for_each(|_| desk.runtime.tick());
    let events = desk.events.take().into_iter();
    let told = events.filter(|(event, _)| event["type"] == "monitors.changed");
    told.map(|(_, audience)| audience).collect()
}

/// The module looks at the monitors, as its page does as it places its window.
fn look(desk: &Desk, module: &InstanceId) {
    desk.call_module(module, Command::ListMonitors, &json!({}))
        .ok();
}

#[test]
fn the_first_monitors_the_desk_sees_are_no_change() {
    let (desk, _) = with_module();
    assert_eq!(ticks(&desk, 3), [[]; 0]);
    let (desk, module) = with_module();
    look(&desk, &module);
    assert_eq!(ticks(&desk, 3), [[]; 0]);
}

#[test]
fn only_modules_are_told_once_a_change_settles_whoever_sees_it_first() {
    for module_first in [false, true] {
        let (desk, module) = with_module();
        ticks(&desk, 2);
        desk.host.plug(vec![keeping_left()]);
        if module_first {
            look(&desk, &module);
        }
        assert_eq!(ticks(&desk, 1), [[]; 0]);
        assert_eq!(ticks(&desk, 1), [[module]], "module first: {module_first}");
        assert_eq!(ticks(&desk, 3), [[]; 0]);
    }
}

#[test]
fn nothing_is_told_while_the_host_cannot_tell_nor_when_the_monitors_come_back_as_they_were() {
    let (desk, module) = with_module();
    ticks(&desk, 2);
    desk.host.plug(vec![]);
    assert_eq!(ticks(&desk, 3), [[]; 0]);
    desk.host.plug(vec![monitor()]);
    assert_eq!(ticks(&desk, 3), [[]; 0]);
    // Changed and back before it settles.
    desk.host.plug(vec![keeping_left()]);
    look(&desk, &module);
    desk.host.plug(vec![monitor()]);
    assert_eq!(ticks(&desk, 3), [[]; 0]);
}
