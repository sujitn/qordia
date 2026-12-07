//! Keeping windows on the monitors there are.

use std::mem;

use qordia_core::lock;
use qordia_windows::{Monitor, Spot, Window, bring_back};

use super::Runtime;

/// The monitors at the last look.
#[derive(Default)]
pub(super) struct Monitors {
    seen: Vec<Monitor>,
    /// Whether they had just changed.
    changed: bool,
}

impl Runtime {
    /// The monitors at the last look, or now if there has been none, with the primary one first.
    pub(super) fn known_monitors(&self) -> Vec<Monitor> {
        let seen = lock(&self.monitors).seen.clone();
        if seen.is_empty() {
            self.ports.host.monitors()
        } else {
            seen
        }
    }

    /// Looks at the monitors out of turn, as when a strip has changed a work area. A change seen
    /// here waits for the next ticks as one seen there does.
    pub(super) fn relook_monitors(&self) {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        if monitors.seen != now {
            monitors.seen = now;
            monitors.changed = true;
        }
    }

    /// Brings windows back from a monitor that is gone. The window system may do so itself, so it
    /// has until the next tick.
    pub(super) fn check_monitors(&self) {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        let changed = monitors.seen != now;
        let look = mem::replace(&mut monitors.changed, changed) && !changed;
        monitors.seen.clone_from(&now);
        drop(monitors);
        if !look {
            return;
        }
        let open: Vec<Window> = self.registry().open_windows().collect();
        for window in open {
            if let Some(corner) = bring_back(&window.state, &now) {
                // It may have just closed.
                let host = &self.ports.host;
                let _moved = host.move_to(&window.instance, Spot::Corner(corner));
            }
        }
    }
}
