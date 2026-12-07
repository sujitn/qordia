//! The window registry: which app each instance belongs to, and where it is in its
//! lifecycle and on the desktop. A pure state machine driven by [`HostEvent`]s.

use std::collections::BTreeMap;

use qordia_core::{AppId, IdGen, InstanceId, Limit};
use qordia_types::windows_v1::WindowEventType;

use crate::WindowError;
use crate::host::{HostEvent, WindowState};

/// Where an app window is in its life. A closed window leaves the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifecycle {
    /// Reserved and requested from the host, not yet confirmed.
    Opening,
    /// The host confirmed the window exists, and last reported it so.
    Open(WindowState),
}

/// An open window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The app instance it shows.
    pub instance: InstanceId,
    /// The instance's app.
    pub app: AppId,
    /// Where it is.
    pub state: WindowState,
}

/// What a host event did to the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Something happened to an open window, or to one that has just closed.
    Event(WindowEventType, Window),
    /// An opening window failed, or closed before it opened. Its slot is free again.
    Failed(InstanceId),
    /// Nothing: the instance is not in the registry, for example a repeated `Closed`, or the
    /// window was already so.
    Ignored,
}

#[derive(Debug)]
struct Entry {
    app: AppId,
    state: Lifecycle,
    /// Whether it is to close, once it is open.
    closing: bool,
    /// When it was reserved, counted in reservations.
    reserved: u64,
}

/// Every app window the platform knows about, with caps from [`Limit::WindowsPerApp`] and
/// [`Limit::Windows`].
#[derive(Debug, Default)]
pub struct WindowRegistry {
    windows: BTreeMap<InstanceId, Entry>,
    /// The reservations made.
    reservations: u64,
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
        self.reservations = self.reservations.saturating_add(1);
        let entry = Entry {
            app: app.clone(),
            state: Lifecycle::Opening,
            closing: false,
            reserved: self.reservations,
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

    /// Every instance, opening or open, with its app.
    pub fn instances(&self) -> impl Iterator<Item = (&InstanceId, &AppId)> {
        self.windows.iter().map(|(id, entry)| (id, &entry.app))
    }

    /// The place of `instance` among its app's windows, opening or open, in the order they were
    /// reserved: 1 for the oldest.
    #[must_use]
    pub fn place(&self, instance: &InstanceId) -> Option<usize> {
        let entry = self.windows.get(instance)?;
        let older = (self.windows.values())
            .filter(|other| other.app == entry.app && other.reserved < entry.reserved);
        Some(older.count() + 1)
    }

    /// Marks every window as closing, and returns their instances.
    pub fn close_all(&mut self) -> Vec<InstanceId> {
        let all = self.windows.iter_mut().map(|(instance, entry)| {
            entry.closing = true;
            instance.clone()
        });
        all.collect()
    }

    /// Whether the window of `instance` is to close.
    #[must_use]
    pub fn closes(&self, instance: &InstanceId) -> bool {
        self.windows.get(instance).is_some_and(|e| e.closing)
    }

    /// Whether any window is to close.
    #[must_use]
    pub fn is_closing(&self) -> bool {
        self.windows.values().any(|entry| entry.closing)
    }

    /// Whether every window is open, and none is to close.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        let open = |entry: &Entry| entry.state != Lifecycle::Opening && !entry.closing;
        self.windows.values().all(open)
    }

    /// Every open window.
    pub fn open_windows(&self) -> impl Iterator<Item = Window> {
        self.windows
            .keys()
            .filter_map(|instance| self.window(instance).ok())
    }

    /// The open window of `instance`.
    ///
    /// # Errors
    ///
    /// [`WindowError::UnknownInstance`] when it is not in the registry, and
    /// [`WindowError::StillOpening`] before the host has reported it open.
    pub fn window(&self, instance: &InstanceId) -> Result<Window, WindowError> {
        match self.windows.get(instance) {
            None => Err(WindowError::UnknownInstance(instance.clone())),
            Some(entry) => match entry.state {
                Lifecycle::Opening => Err(WindowError::StillOpening(instance.clone())),
                Lifecycle::Open(state) => Ok(Window {
                    instance: instance.clone(),
                    app: entry.app.clone(),
                    state,
                }),
            },
        }
    }

    /// Frees the slot of an opening instance whose request the host refused, so no report
    /// will ever come for it.
    ///
    /// # Errors
    ///
    /// [`WindowError::UnknownInstance`] when it is not in the registry, and
    /// [`WindowError::IllegalTransition`] when it is already open.
    pub fn release(&mut self, instance: &InstanceId) -> Result<(), WindowError> {
        match self.window(instance) {
            Ok(_) => Err(WindowError::IllegalTransition(instance.clone())),
            Err(WindowError::StillOpening(_)) => {
                self.windows.remove(instance);
                Ok(())
            }
            Err(unknown) => Err(unknown),
        }
    }

    /// Applies what the host reported. Every event is handled in every state: events that
    /// change nothing are [`Change::Ignored`], and impossible ones are errors that leave the
    /// registry unchanged. Until a window has opened, only whether it does matters: the report
    /// that it has says where.
    ///
    /// # Errors
    ///
    /// [`WindowError::IllegalTransition`] for `Opened` or `OpenFailed` on an open window.
    pub fn apply(&mut self, event: &HostEvent) -> Result<Change, WindowError> {
        let instance = event.instance();
        let Some(entry) = self.windows.get_mut(instance) else {
            return Ok(Change::Ignored);
        };
        let (what, state) = match (entry.state, event) {
            (Lifecycle::Opening, HostEvent::Opened { state, .. }) => {
                (WindowEventType::AppLaunched, *state)
            }
            (Lifecycle::Opening, HostEvent::OpenFailed { .. } | HostEvent::Closed(_)) => {
                self.windows.remove(instance);
                return Ok(Change::Failed(instance.clone()));
            }
            // Whoever owns a window decides what the user closing it means.
            (Lifecycle::Opening, _) | (_, HostEvent::CloseRequested(_)) => {
                return Ok(Change::Ignored);
            }
            (Lifecycle::Open(state), _) => {
                let next = after(state, event);
                next.ok_or_else(|| WindowError::IllegalTransition(instance.clone()))?
            }
        };
        if what != WindowEventType::AppClosed && entry.state == Lifecycle::Open(state) {
            return Ok(Change::Ignored);
        }
        entry.state = Lifecycle::Open(state);
        let window = Window {
            instance: instance.clone(),
            app: entry.app.clone(),
            state,
        };
        if what == WindowEventType::AppClosed {
            self.windows.remove(instance);
        }
        Ok(Change::Event(what, window))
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
}

/// What `event` is for an open window in `state`, and how it leaves it. `None` for one that
/// does not change an open window's state.
fn after(state: WindowState, event: &HostEvent) -> Option<(WindowEventType, WindowState)> {
    Some(match *event {
        HostEvent::Opened { .. } | HostEvent::OpenFailed { .. } | HostEvent::CloseRequested(_) => {
            return None;
        }
        HostEvent::Closed(_) => (WindowEventType::AppClosed, state),
        HostEvent::Moved { corner, .. } => {
            let next = WindowState { corner, ..state };
            (WindowEventType::WindowMoved, next)
        }
        HostEvent::Resized {
            size, maximised, ..
        } => {
            let next = WindowState {
                size,
                maximised,
                ..state
            };
            (WindowEventType::WindowResized, next)
        }
        HostEvent::Focused { focused, .. } => {
            let what = if focused {
                WindowEventType::WindowFocused
            } else {
                WindowEventType::WindowBlurred
            };
            (what, WindowState { focused, ..state })
        }
    })
}

#[cfg(test)]
mod tests;
