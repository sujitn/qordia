//! Keeping windows on the monitors there are.

use qordia_core::lock;
use qordia_types::monitors_changed_v1::{MonitorsChanged, MonitorsChangedType};
use qordia_windows::{Monitor, Spot, Window, bring_back};

use super::Runtime;
use crate::events::Event;

/// The monitors at the last look.
#[derive(Default)]
pub(super) struct Monitors {
    seen: Vec<Monitor>,
    /// How many more ticks they must stay as seen before windows are brought back.
    settling: u8,
    /// The monitors as they last settled, which modules are told have changed once others
    /// settle. The first ones the desk sees are no change.
    settled: Vec<Monitor>,
}

impl Monitors {
    /// Notes `now` as seen, unless the host could not tell, and answers whether they changed. A
    /// change waits `settling` ticks.
    fn note(&mut self, now: &[Monitor], settling: u8) -> bool {
        if now.is_empty() || self.seen == now {
            return false;
        }
        now.clone_into(&mut self.seen);
        self.settling = settling;
        true
    }
}

/// The ticks a change seen as the desk ticks waits, as the window system may bring windows back
/// itself. A change seen between ticks waits one more, so it gets a whole tick too.
const SETTLING: u8 = 1;

impl Runtime {
    /// The monitors now, with the primary one first, looked at out of turn, as when a module
    /// places its window, which a page may do as it hears the screen change, before the desk
    /// ticks, or a workspace reopens. The last ones seen, if the host cannot tell.
    pub(super) fn monitors_now(&self) -> Vec<Monitor> {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        monitors.note(&now, SETTLING + 1);
        monitors.seen.clone()
    }

    /// Brings windows back from a monitor that is gone, has each module window that keeps a strip
    /// keep it again, and tells the modules the monitors changed. The window system may bring
    /// windows back itself, so it has until the next tick. A host that cannot tell the monitors
    /// changes nothing.
    pub(super) fn check_monitors(&self) {
        let now = self.ports.host.monitors();
        let mut monitors = lock(&self.monitors);
        if now.is_empty() || monitors.note(&now, SETTLING) {
            return;
        }
        let settling = monitors.settling;
        monitors.settling = settling.saturating_sub(1);
        if settling != 1 {
            return;
        }
        let tell = !monitors.settled.is_empty() && monitors.settled != now;
        monitors.settled.clone_from(&now);
        drop(monitors);
        let open: Vec<Window> = self.registry().open_windows().collect();
        for window in open {
            if let Some(corner) = bring_back(&window.state, &now) {
                // It may have just closed.
                let host = &self.ports.host;
                let _moved = host.move_to(&window.instance, Spot::Corner(corner));
            }
        }
        self.keep_strips_again();
        if tell {
            let changed = MonitorsChanged {
                type_: MonitorsChangedType::MonitorsChanged,
            };
            let audience = self.module_instances(|_| true);
            self.announce(&Event::MonitorsChanged(changed), &audience);
        }
    }
}
