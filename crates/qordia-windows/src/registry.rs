//! The window registry: which app each instance belongs to, and where it is in its
//! lifecycle. A pure state machine driven by [`HostEvent`]s.

use std::collections::BTreeMap;

use qordia_core::{AppId, IdGen, InstanceId, Limit};

use crate::WindowError;
use crate::host::HostEvent;

/// Where an app window is in its life. A closed window leaves the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifecycle {
    /// Reserved and requested from the host, not yet confirmed.
    Opening,
    /// The host confirmed the window exists.
    Open,
}

/// What a host event did to the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// An opening window opened.
    Launched {
        /// Its app.
        app: AppId,
        /// The instance.
        instance: InstanceId,
    },
    /// An open window closed.
    Closed {
        /// Its app.
        app: AppId,
        /// The instance.
        instance: InstanceId,
    },
    /// An opening window failed, or closed before it opened. Its slot is free again.
    Failed {
        /// Its app.
        app: AppId,
        /// The instance.
        instance: InstanceId,
    },
    /// The instance is not in the registry, for example a repeated `Closed`.
    Ignored,
}

#[derive(Debug)]
struct Entry {
    app: AppId,
    state: Lifecycle,
}

/// Every app window the platform knows about, with caps from [`Limit::WindowsPerApp`] and
/// [`Limit::Windows`].
#[derive(Debug, Default)]
pub struct WindowRegistry {
    windows: BTreeMap<InstanceId, Entry>,
}

impl WindowRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves a new instance of `app`, opening until the host reports on it.
    ///
    /// # Errors
    ///
    /// [`WindowError::Core`] when `app` or the platform has no window slot left, and
    /// [`WindowError::DuplicateInstance`] when `ids` repeats an id still in use.
    pub fn reserve(&mut self, app: &AppId, ids: &dyn IdGen) -> Result<InstanceId, WindowError> {
        let of_app = self.windows.values().filter(|e| e.app == *app).count();
        Limit::WindowsPerApp.check(of_app + 1)?;
        Limit::Windows.check(self.windows.len() + 1)?;
        let instance = InstanceId::generate(ids);
        if self.windows.contains_key(&instance) {
            return Err(WindowError::DuplicateInstance(instance));
        }
        let entry = Entry {
            app: app.clone(),
            state: Lifecycle::Opening,
        };
        self.windows.insert(instance.clone(), entry);
        debug_assert!(self.windows.len() <= Limit::Windows.max());
        Ok(instance)
    }

    /// Frees the slot of an opening instance whose request the host refused, so no report
    /// will ever come for it.
    ///
    /// # Errors
    ///
    /// [`WindowError::UnknownInstance`] when it is not in the registry, and
    /// [`WindowError::IllegalTransition`] when it is already open.
    pub fn release(&mut self, instance: &InstanceId) -> Result<(), WindowError> {
        match self.state(instance) {
            None => Err(WindowError::UnknownInstance(instance.clone())),
            Some(Lifecycle::Open) => Err(WindowError::IllegalTransition(instance.clone())),
            Some(Lifecycle::Opening) => {
                self.windows.remove(instance);
                Ok(())
            }
        }
    }

    /// Whether the window of `instance` may be asked to close now: only an open one can.
    ///
    /// # Errors
    ///
    /// [`WindowError::UnknownInstance`] when it is not in the registry, and
    /// [`WindowError::StillOpening`] before the host has reported it open.
    pub fn closable(&self, instance: &InstanceId) -> Result<(), WindowError> {
        match self.state(instance) {
            None => Err(WindowError::UnknownInstance(instance.clone())),
            Some(Lifecycle::Opening) => Err(WindowError::StillOpening(instance.clone())),
            Some(Lifecycle::Open) => Ok(()),
        }
    }

    /// Applies what the host reported. Every event is handled in every state: events for
    /// unknown instances are [`Change::Ignored`], and impossible ones are errors that leave
    /// the registry unchanged.
    ///
    /// # Errors
    ///
    /// [`WindowError::IllegalTransition`] for `Opened` or `OpenFailed` on an open window.
    pub fn apply(&mut self, event: &HostEvent) -> Result<Change, WindowError> {
        let instance = match event {
            HostEvent::Opened(instance)
            | HostEvent::OpenFailed { instance, .. }
            | HostEvent::Closed(instance) => instance,
        };
        let Some(entry) = self.windows.get_mut(instance) else {
            return Ok(Change::Ignored);
        };
        let (app, id) = (entry.app.clone(), instance.clone());
        let change = match (entry.state, event) {
            (Lifecycle::Opening, HostEvent::Opened(_)) => {
                entry.state = Lifecycle::Open;
                return Ok(Change::Launched { app, instance: id });
            }
            (Lifecycle::Opening, _) => Change::Failed { app, instance: id },
            (Lifecycle::Open, HostEvent::Closed(_)) => Change::Closed { app, instance: id },
            (Lifecycle::Open, _) => return Err(WindowError::IllegalTransition(id)),
        };
        self.windows.remove(instance);
        Ok(change)
    }

    /// Number of windows, opening or open.
    #[must_use]
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    /// Whether no window is opening or open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    fn state(&self, instance: &InstanceId) -> Option<Lifecycle> {
        self.windows.get(instance).map(|e| e.state)
    }
}

#[cfg(test)]
mod tests {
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
        let (mut registry, ids, chart) =
            (WindowRegistry::new(), SequentialIdGen::new(), app("chart"));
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
        let (mut registry, ids, news) =
            (WindowRegistry::new(), SequentialIdGen::new(), app("news"));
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
    fn a_repeated_id_is_rejected() {
        let mut registry = WindowRegistry::new();
        let first = registry
            .reserve(&app("a"), &SequentialIdGen::starting_at(7))
            .unwrap();
        let again = registry.reserve(&app("a"), &SequentialIdGen::starting_at(7));
        assert_eq!(again, Err(WindowError::DuplicateInstance(first)));
        assert_eq!(registry.len(), 1);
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
}
