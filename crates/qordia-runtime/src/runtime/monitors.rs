//! Keeping windows on the monitors there are.

use qordia_core::lock;
use qordia_windows::{Monitor, Spot, Window, bring_back};

use super::Runtime;

/// The monitors at the last look.
#[derive(Default)]
pub(super) struct Monitors {
    seen: Vec<Monitor>,
    /// How many more ticks they must stay as seen before windows are brought back.
    settling: u8,
}

/// The ticks a change seen as the desk ticks waits, as the window system may bring windows back
/// itself. A change seen between ticks waits one more, so it gets a whole tick too.
const SETTLING: u8 = 1;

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

    /// Looks at the monitors out of turn, as when a strip has changed a work area.
    pub(super) fn relook_monitors(&self) {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        if monitors.seen != now {
            monitors.seen = now;
            monitors.settling = SETTLING + 1;
        }
    }

    /// Brings windows back from a monitor that is gone, and has each module window that keeps a
    /// strip keep it again. The window system may bring windows back itself, so it has until the
    /// next tick.
    pub(super) fn check_monitors(&self) {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        let look = if monitors.seen == now {
            let settling = monitors.settling;
            monitors.settling = settling.saturating_sub(1);
            settling == 1
        } else {
            monitors.settling = SETTLING;
            false
        };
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
        self.keep_strips_again();
    }
}
