//! The desk's hotkeys. The operating system gives them to the desk only while one of its windows
//! has the keyboard, so they never take keys from other programs. When in doubt they are off: a
//! window that hides or closes loses the keyboard whatever the host reports, and nobody gets it
//! back without the host saying so.

use qordia_core::{InstanceId, lock};
use qordia_manifest::Hotkey;

use super::Runtime;

impl Runtime {
    /// The user pressed `hotkey` in one of the desk's windows: runs its command for them. The
    /// system may still give the desk a key for a moment after the keyboard has left it.
    pub fn press(&self, hotkey: &Hotkey) {
        if lock(&self.keyboard).is_none() {
            return tracing::debug!(%hotkey, "a hotkey pressed outside the desk");
        }
        let mut commands = self.modules.commands().iter();
        let Some(command) = commands.find(|c| c.item.hotkey.as_ref() == Some(hotkey)) else {
            return tracing::warn!(%hotkey, "no command has this hotkey");
        };
        self.run_for_user(&command.item.id);
    }

    /// The host reports that the window of `instance` gained or lost the keyboard.
    pub(super) fn keyboard_moved(&self, instance: &InstanceId, focused: bool) {
        self.with_keyboard(|holder| {
            if focused {
                *holder = Some(instance.clone());
            } else if holder.as_ref() == Some(instance) {
                *holder = None;
            }
        });
    }

    /// Takes the keyboard from a window that has hidden, or from all of them while nobody is
    /// signed in.
    pub(super) fn recheck_keyboard(&self) {
        self.with_keyboard(|_| {});
    }

    /// Makes `change` to the window that has the keyboard, which must be an app's window or a
    /// module's that its module shows, while someone is signed in. Then asks the system for the
    /// desk's hotkeys, or for none, if that changes whether the desk should have them.
    fn with_keyboard(&self, change: impl FnOnce(&mut Option<InstanceId>)) {
        let mut holder = lock(&self.keyboard);
        let was = holder.is_some();
        change(&mut holder);
        let shown = |instance: &InstanceId| {
            self.module_shows(instance) || self.registry().app_of(instance).is_some()
        };
        if self.user().is_err() || !holder.as_ref().is_some_and(shown) {
            *holder = None;
        }
        let on = holder.is_some();
        if on == was {
            return;
        }
        let keys: Vec<Hotkey> = if on {
            let commands = self.modules.commands().iter();
            commands.filter_map(|c| c.item.hotkey.clone()).collect()
        } else {
            Vec::new()
        };
        tracing::debug!(on, count = keys.len(), "the desk's hotkeys");
        self.ports.hotkeys.set(&keys);
    }
}
