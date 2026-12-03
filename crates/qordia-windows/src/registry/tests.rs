//! The registry's lifecycle, caps and ids, with a property over any event sequence.

use super::*;
use crate::host::HostError;
use proptest::prelude::*;
use qordia_core::CoreError;
use qordia_core::fakes::SequentialIdGen;

fn app(name: &str) -> AppId {
    AppId::parse(name).unwrap()
}

fn failed(instance: &InstanceId) -> HostEvent {
    HostEvent::OpenFailed {
        instance: instance.clone(),
        reason: HostError::Failed("test".to_owned()),
    }
}

#[test]
fn a_window_opens_then_closes() {
    let (mut registry, ids, blotter) = (
        WindowRegistry::new(),
        SequentialIdGen::new(),
        app("blotter"),
    );
    let instance = registry.reserve(&blotter, &ids).unwrap();
    assert_eq!(
        registry.closable(&instance),
        Err(WindowError::StillOpening(instance.clone()))
    );
    let launched = registry
        .apply(&HostEvent::Opened(instance.clone()))
        .unwrap();
    let expected = Change::Launched {
        app: blotter.clone(),
        instance: instance.clone(),
    };
    assert_eq!(launched, expected);
    assert_eq!(registry.closable(&instance), Ok(()));
    let closed = registry
        .apply(&HostEvent::Closed(instance.clone()))
        .unwrap();
    assert_eq!(
        closed,
        Change::Closed {
            app: blotter,
            instance: instance.clone()
        }
    );
    assert!(registry.is_empty());
    assert_eq!(
        registry.apply(&HostEvent::Closed(instance.clone())),
        Ok(Change::Ignored)
    );
    assert_eq!(
        registry.closable(&instance),
        Err(WindowError::UnknownInstance(instance))
    );
}

#[test]
fn an_opening_window_that_fails_closes_or_is_refused_frees_its_slot() {
    let (mut registry, ids, chart) = (WindowRegistry::new(), SequentialIdGen::new(), app("chart"));
    let first = registry.reserve(&chart, &ids).unwrap();
    let second = registry.reserve(&chart, &ids).unwrap();
    let third = registry.reserve(&chart, &ids).unwrap();
    let change = registry.apply(&failed(&first)).unwrap();
    assert_eq!(
        change,
        Change::Failed {
            app: chart.clone(),
            instance: first
        }
    );
    let change = registry.apply(&HostEvent::Closed(second.clone())).unwrap();
    assert_eq!(
        change,
        Change::Failed {
            app: chart,
            instance: second.clone()
        }
    );
    assert_eq!(registry.release(&third), Ok(()));
    assert_eq!(registry.len(), 0);
    assert_eq!(
        registry.apply(&HostEvent::Opened(second)),
        Ok(Change::Ignored)
    );
    assert_eq!(
        registry.release(&third),
        Err(WindowError::UnknownInstance(third))
    );
}

#[test]
fn an_open_window_cannot_open_fail_or_be_released() {
    let (mut registry, ids, news) = (WindowRegistry::new(), SequentialIdGen::new(), app("news"));
    let instance = registry.reserve(&news, &ids).unwrap();
    registry
        .apply(&HostEvent::Opened(instance.clone()))
        .unwrap();
    for event in [HostEvent::Opened(instance.clone()), failed(&instance)] {
        assert_eq!(
            registry.apply(&event),
            Err(WindowError::IllegalTransition(instance.clone()))
        );
    }
    assert_eq!(
        registry.release(&instance),
        Err(WindowError::IllegalTransition(instance.clone()))
    );
    assert_eq!(registry.state(&instance), Some(Lifecycle::Open));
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
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..3).prop_map(Op::Reserve),
        any::<u8>().prop_map(Op::Opened),
        any::<u8>().prop_map(Op::Failed),
        any::<u8>().prop_map(Op::Closed),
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
                Op::Opened(n) => pick(&issued, n).map(HostEvent::Opened),
                Op::Failed(n) => pick(&issued, n).map(|i| failed(&i)),
                Op::Closed(n) => pick(&issued, n).map(HostEvent::Closed),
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
