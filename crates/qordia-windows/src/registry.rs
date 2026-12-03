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
        let instance = InstanceId::generate(ids);
        self.reserve_as(app, instance.clone())?;
        Ok(instance)
    }

    /// Reserves `instance`, an id chosen elsewhere, as a new instance of `app`, opening until
    /// the host reports on it.
    ///
    /// # Errors
    ///
    /// [`WindowError::Core`] when `app` or the platform has no window slot left, and
    /// [`WindowError::DuplicateInstance`] when `instance` is still in use.
    pub fn reserve_as(&mut self, app: &AppId, instance: InstanceId) -> Result<(), WindowError> {
        let of_app = self.windows.values().filter(|e| e.app == *app).count();
        Limit::WindowsPerApp.check(of_app + 1)?;
        Limit::Windows.check(self.windows.len() + 1)?;
        if self.windows.contains_key(&instance) {
            return Err(WindowError::DuplicateInstance(instance));
        }
        let entry = Entry {
            app: app.clone(),
            state: Lifecycle::Opening,
        };
        self.windows.insert(instance, entry);
        debug_assert!(self.windows.len() <= Limit::Windows.max());
        Ok(())
    }

    /// The app of `instance`, whether its window is opening or open.
    #[must_use]
    pub fn app_of(&self, instance: &InstanceId) -> Option<&AppId> {
        self.windows.get(instance).map(|entry| &entry.app)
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
mod tests;
