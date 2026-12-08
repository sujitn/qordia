//! The registry's lifecycle, caps and ids, with a property over any event sequence.

use super::*;
use crate::geometry::{Corner, Size};
use crate::host::HostError;
use proptest::prelude::*;
use qordia_core::CoreError;
use qordia_core::fakes::SequentialIdGen;

fn app(name: &str) -> AppId {
    AppId::parse(name).unwrap()
}

const STATE: WindowState = WindowState {
    corner: Corner {
        x: 40,
        y: 30,
        dpi: 96,
    },
    size: Size::DEFAULT,
    maximised: false,
    focused: true,
};

fn opened(instance: &InstanceId) -> HostEvent {
    HostEvent::Opened {
        instance: instance.clone(),
        state: STATE,
    }
}

fn failed(instance: &InstanceId) -> HostEvent {
    HostEvent::OpenFailed {
        instance: instance.clone(),
        reason: HostError::Failed("test".to_owned()),
    }
}

fn moved(instance: &InstanceId, x: i32) -> HostEvent {
    HostEvent::Moved {
        instance: instance.clone(),
        corner: Corner { x, y: 0, dpi: 96 },
    }
}

fn focused(instance: &InstanceId, focused: bool) -> HostEvent {
    HostEvent::Focused {
        instance: instance.clone(),
        focused,
    }
}

#[test]
fn the_desk_is_settled_once_its_windows_are_open_and_none_is_to_close() {
    let (mut registry, ids) = (WindowRegistry::new(), SequentialIdGen::new());
    let first = registry.reserve(&app("blotter"), &ids).unwrap();
    assert!(!registry.is_settled() && !registry.is_closing());
    registry.apply(&opened(&first)).unwrap();
    assert!(registry.is_settled());
    assert_eq!(registry.close_all(), std::slice::from_ref(&first));
    let second = registry.reserve(&app("blotter"), &ids).unwrap();
    assert!(registry.closes(&first) && !registry.closes(&second));
    assert!(registry.is_closing());
    registry.apply(&opened(&second)).unwrap();
    assert!(!registry.is_settled());
    registry.apply(&HostEvent::Closed(first)).unwrap();
    assert!(registry.is_settled() && !registry.is_closing());
}

#[test]
fn a_window_opens_then_closes() {
    let (mut registry, ids, blotter) = (
        WindowRegistry::new(),
        SequentialIdGen::new(),
        app("blotter"),
    );
    let instance = registry.reserve(&blotter, &ids).unwrap();
    let opening = WindowError::StillOpening(instance.clone());
    assert_eq!(registry.window(&instance), Err(opening));
    assert_eq!(registry.open_windows().count(), 0);
    let window = Window {
        instance: instance.clone(),
        app: blotter,
        state: STATE,
    };
    let launched = registry.apply(&opened(&instance)).unwrap();
    let event = Change::Event(WindowEventType::AppLaunched, window.clone());
    assert_eq!(launched, event);
    assert_eq!(registry.window(&instance), Ok(window.clone()));
    assert!(registry.open_windows().eq([window.clone()]));

    let close = HostEvent::Closed(instance.clone());
    let closed = registry.apply(&close).unwrap();
    assert_eq!(closed, Change::Event(WindowEventType::AppClosed, window));
    assert!(registry.is_empty());
    assert_eq!(registry.apply(&close), Ok(Change::Ignored));
    let unknown = WindowError::UnknownInstance(instance.clone());
    assert_eq!(registry.window(&instance), Err(unknown));
}

#[test]
fn an_open_window_keeps_what_the_host_last_reported() {
    let (mut registry, ids) = (WindowRegistry::new(), SequentialIdGen::new());
    let instance = registry.reserve(&app("chart"), &ids).unwrap();
    // The report that the window opened says where it is, so what comes before is dropped.
    assert_eq!(registry.apply(&moved(&instance, 9)), Ok(Change::Ignored));
    registry.apply(&opened(&instance)).unwrap();
    let resized = HostEvent::Resized {
        instance: instance.clone(),
        size: Size::MIN,
        maximised: true,
    };
    let reports = [
        (moved(&instance, 5), WindowEventType::WindowMoved),
        (resized, WindowEventType::WindowResized),
        (focused(&instance, false), WindowEventType::WindowBlurred),
        (focused(&instance, true), WindowEventType::WindowFocused),
    ];
    for (report, what) in reports {
        let change = registry.apply(&report).unwrap();
        let window = registry.window(&instance).unwrap();
        assert_eq!(change, Change::Event(what, window));
        assert_eq!(registry.apply(&report), Ok(Change::Ignored), "no change");
    }
    let expected = WindowState {
        corner: Corner {
            x: 5,
            y: 0,
            dpi: 96,
        },
        size: Size::MIN,
        maximised: true,
        focused: true,
    };
    assert_eq!(registry.window(&instance).unwrap().state, expected);
}

#[test]
fn an_opening_window_that_fails_closes_or_is_refused_frees_its_slot() {
    let (mut registry, ids, chart) = (WindowRegistry::new(), SequentialIdGen::new(), app("chart"));
    let first = registry.reserve(&chart, &ids).unwrap();
    let second = registry.reserve(&chart, &ids).unwrap();
    let third = registry.reserve(&chart, &ids).unwrap();
    let change = registry.apply(&failed(&first)).unwrap();
    assert_eq!(change, Change::Failed(first));
    let change = registry.apply(&HostEvent::Closed(second.clone())).unwrap();
    assert_eq!(change, Change::Failed(second.clone()));
    assert_eq!(registry.release(&third), Ok(()));
    assert_eq!(registry.len(), 0);
    assert_eq!(registry.apply(&opened(&second)), Ok(Change::Ignored));
    assert_eq!(
        registry.release(&third),
        Err(WindowError::UnknownInstance(third))
    );
}

#[test]
fn an_open_window_cannot_open_fail_or_be_released() {
    let (mut registry, ids, news) = (WindowRegistry::new(), SequentialIdGen::new(), app("news"));
    let instance = registry.reserve(&news, &ids).unwrap();
    registry.apply(&opened(&instance)).unwrap();
    let illegal = WindowError::IllegalTransition(instance.clone());
    for event in [opened(&instance), failed(&instance)] {
        assert_eq!(registry.apply(&event), Err(illegal.clone()));
    }
    assert_eq!(registry.release(&instance), Err(illegal));
    assert_eq!(registry.window(&instance).unwrap().state, STATE);
}

#[test]
fn windows_per_app_is_capped_at_the_boundary() {
    let (mut registry, ids, a) = (WindowRegistry::new(), SequentialIdGen::new(), app("a"));
    let max = Limit::WindowsPerApp.max();
    for _ in 0..max {
        registry.reserve(&a, &ids).unwrap();
    }
    let error = registry.reserve(&a, &ids).unwrap_err();
    let expected = CoreError::LimitExceeded {
        limit: Limit::WindowsPerApp,
        max,
        actual: max + 1,
    };
    assert_eq!(error, WindowError::Core(expected));
    assert!(registry.reserve(&app("b"), &ids).is_ok());
}

#[test]
#[cfg_attr(
    miri,
    ignore = "256 reservations take half a minute under Miri; the test step runs it"
)]
fn total_windows_are_capped_at_the_boundary() {
    let (mut registry, ids) = (WindowRegistry::new(), SequentialIdGen::new());
    let apps: Vec<AppId> = (0..16).map(|n| app(&format!("app{n}"))).collect();
    let max = Limit::Windows.max();
    for a in apps.iter().cycle().take(max) {
        registry.reserve(a, &ids).unwrap();
    }
    let error = registry.reserve(&app("one-more"), &ids).unwrap_err();
    let expected = CoreError::LimitExceeded {
        limit: Limit::Windows,
        max,
        actual: max + 1,
    };
    assert_eq!(error, WindowError::Core(expected));
}

#[test]
fn an_id_in_use_is_rejected() {
    let mut registry = WindowRegistry::new();
    let first = registry
        .reserve(&app("a"), &SequentialIdGen::starting_at(7))
        .unwrap();
    let again = registry.reserve(&app("a"), &SequentialIdGen::starting_at(7));
    assert_eq!(again, Err(WindowError::DuplicateInstance(first.clone())));
    let chosen = registry.reserve_as(&app("b"), first.clone());
    assert_eq!(chosen, Err(WindowError::DuplicateInstance(first.clone())));
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.app_of(&first), Some(&app("a")));
    let other = InstanceId::generate(&SequentialIdGen::starting_at(8));
    assert_eq!(registry.app_of(&other), None);
    registry.reserve_as(&app("b"), other.clone()).unwrap();
    assert_eq!(registry.app_of(&other), Some(&app("b")));
}

#[derive(Clone, Debug)]
enum Op {
    Reserve(usize),
    Opened(u8),
    Failed(u8),
    Closed(u8),
    CloseRequested(u8),
    Moved(u8),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..3).prop_map(Op::Reserve),
        any::<u8>().prop_map(Op::Opened),
        any::<u8>().prop_map(Op::Failed),
        any::<u8>().prop_map(Op::Closed),
        any::<u8>().prop_map(Op::CloseRequested),
        any::<u8>().prop_map(Op::Moved),
    ]
}

/// Miri interprets every step, so it gets shorter sequences.
const MAX_OPS: usize = if cfg!(miri) { 40 } else { 300 };

proptest! {
    /// No event sequence leaks a slot or breaks a cap, and closing everything empties it.
    #[test]
    fn slots_never_leak(ops in proptest::collection::vec(op(), 0..MAX_OPS)) {
        let (mut registry, ids) = (WindowRegistry::new(), SequentialIdGen::new());
        let apps = [app("app0"), app("app1"), app("app2")];
        let mut issued: Vec<InstanceId> = Vec::new();
        let pick = |issued: &[InstanceId], n: u8| issued.get(usize::from(n) % issued.len().max(1)).cloned();
        for op in ops {
            let event = match op {
                Op::Reserve(n) => {
                    if let Some(a) = apps.get(n) && let Ok(id) = registry.reserve(a, &ids) { issued.push(id); }
                    continue;
                }
                Op::Opened(n) => pick(&issued, n).map(|i| opened(&i)),
                Op::Failed(n) => pick(&issued, n).map(|i| failed(&i)),
                Op::Closed(n) => pick(&issued, n).map(HostEvent::Closed),
                Op::CloseRequested(n) => {
                    let kept = pick(&issued, n).map(HostEvent::CloseRequested);
                    let before = registry.len();
                    let change = kept.map(|event| registry.apply(&event));
                    prop_assert!(change.is_none_or(|change| change == Ok(Change::Ignored)));
                    prop_assert_eq!(registry.len(), before);
                    continue;
                }
                Op::Moved(n) => pick(&issued, n).map(|i| moved(&i, n.into())),
            };
            if let Some(event) = event {
                let _ignored_or_illegal = registry.apply(&event);
            }
            prop_assert!(registry.len() <= apps.len() * Limit::WindowsPerApp.max());
        }
        for instance in &issued {
            let change = registry.apply(&HostEvent::Closed(instance.clone()));
            prop_assert!(change.is_ok());
        }
        prop_assert!(registry.is_empty());
    }
}

#[test]
fn windows_take_their_place_among_their_apps_in_the_order_they_were_reserved() {
    let mut registry = WindowRegistry::new();
    let ids = SequentialIdGen::default();
    let (chart, news) = (app("chart"), app("news"));
    // Ids that sort against the order the windows open in, as random ones may.
    let late = InstanceId::parse("00000000-0000-0000-0000-000000000009").unwrap();
    let first = registry.reserve(&chart, &ids).unwrap();
    registry.reserve(&news, &ids).unwrap();
    registry.reserve_as(&chart, late.clone()).unwrap();
    let second = registry.reserve(&chart, &ids).unwrap();
    let places = [&first, &late, &second].map(|instance| registry.place(instance));
    assert_eq!(places, [Some(1), Some(2), Some(3)]);
    registry.apply(&failed(&first)).unwrap();
    assert_eq!(registry.place(&second), Some(2));
    assert_eq!(registry.place(&first), None);
}
