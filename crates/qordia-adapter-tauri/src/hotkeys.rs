//! The desk's hotkeys, through Tauri's global-shortcut plugin. The runtime says which keys the
//! desk wants; one thread registers them with the system, latest wish first, since the plugin
//! registers each on the event loop and waits for it.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use qordia_core::lock;
use qordia_manifest::Hotkey;
use qordia_runtime::Hotkeys;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{
    Builder, GlobalShortcut, Shortcut, ShortcutEvent, ShortcutState,
};

use crate::desk::with_desk;

/// How long the desk keeps its hotkeys once it may give them back: the keyboard moving between
/// two of its windows can turn them off and on again.
const LINGER: Duration = Duration::from_millis(100);
/// How long the desk waits to ask the system again for hotkeys it refused, and how many times it
/// asks: another desk may hold a key for a moment as the keyboard leaves it.
const RETRY: Duration = Duration::from_millis(250);
const TRIES: u32 = 8;

/// The hotkeys the desk wants, until the thread that registers them takes them.
#[derive(Default)]
struct Wanted {
    keys: Mutex<Option<Vec<Hotkey>>>,
    changed: Condvar,
}

/// The `Hotkeys` port over the global-shortcut plugin.
struct OsHotkeys {
    wanted: Arc<Wanted>,
}

impl Hotkeys for OsHotkeys {
    fn set(&self, keys: &[Hotkey]) {
        *lock(&self.wanted.keys) = Some(keys.to_vec());
        self.wanted.changed.notify_one();
    }
}

/// Puts the global-shortcut plugin on `app`, and answers the desk's hotkeys over it. Where the
/// plugin cannot start, as on a system without global shortcuts, the desk has no hotkeys and
/// says so once.
pub fn hotkeys<R: Runtime>(app: &AppHandle<R>) -> Arc<dyn Hotkeys> {
    let wanted = Arc::new(Wanted::default());
    let (app, keeping) = (app.clone(), Arc::clone(&wanted));
    let started = app
        .plugin(Builder::new().build())
        .map_err(|e| e.to_string());
    let started = started.and_then(|()| {
        let thread = thread::Builder::new().name("qordia-hotkeys".to_owned());
        let keep = move || keep(&app, &keeping);
        thread.spawn(keep).map(drop).map_err(|e| e.to_string())
    });
    if let Err(error) = started {
        tracing::warn!(%error, "the desk has no hotkeys");
    }
    Arc::new(OsHotkeys { wanted })
}

/// Registers the hotkeys the desk wants, for as long as the app runs.
fn keep<R: Runtime>(app: &AppHandle<R>, wanted: &Wanted) {
    let Some(shortcuts) = app.try_state::<GlobalShortcut<R>>() else {
        tracing::warn!("the global-shortcut plugin is missing, so the desk has no hotkeys");
        return;
    };
    let (mut registered, mut refused) = (BTreeMap::new(), BTreeSet::new());
    let (mut keys, mut tries, mut settled) = (Vec::new(), 0, true);
    loop {
        match next(wanted, !settled && tries < TRIES) {
            Some(newer) => (keys, tries) = (newer, 0),
            None => tries += 1,
        }
        if keys.is_empty() && !registered.is_empty() {
            thread::sleep(LINGER);
            if lock(&wanted.keys).is_some() {
                continue;
            }
        }
        settled = apply(&shortcuts, &keys, &mut registered, &mut refused);
    }
}

/// The hotkeys the desk wants next. With `retry`, none if it wants nothing new within [`RETRY`].
fn next(wanted: &Wanted, retry: bool) -> Option<Vec<Hotkey>> {
    let (keys, changed) = (lock(&wanted.keys), &wanted.changed);
    let none = |keys: &mut Option<Vec<Hotkey>>| keys.is_none();
    let mut keys = if retry {
        let after = changed.wait_timeout_while(keys, RETRY, none);
        after.unwrap_or_else(PoisonError::into_inner).0
    } else {
        changed
            .wait_while(keys, none)
            .unwrap_or_else(PoisonError::into_inner)
    };
    keys.take()
}

/// Unregisters the hotkeys not in `keys`, then registers those in it, each running its command
/// when pressed, and answers whether the system has given the desk just those. One the system
/// refuses, as when another program has it, is reported the first time.
fn apply<R: Runtime>(
    shortcuts: &GlobalShortcut<R>,
    keys: &[Hotkey],
    registered: &mut BTreeMap<u32, Shortcut>,
    refused: &mut BTreeSet<u32>,
) -> bool {
    let wanted: BTreeMap<u32, (Shortcut, &Hotkey)> = keys
        .iter()
        .filter_map(|hotkey| shortcut(hotkey).map(|key| (key.id(), (key, hotkey))))
        .collect();
    registered.retain(|id, key| {
        if wanted.contains_key(id) {
            return true;
        }
        let kept = shortcuts.unregister(*key);
        if let Err(error) = &kept {
            tracing::warn!(%error, "cannot give a hotkey back to the system");
        }
        kept.is_err()
    });
    for (&id, &(key, hotkey)) in &wanted {
        if registered.contains_key(&id) {
            continue;
        }
        let pressed = hotkey.clone();
        let press = move |app: &AppHandle<R>, _: &Shortcut, event: ShortcutEvent| {
            if event.state == ShortcutState::Pressed {
                let hotkey = pressed.clone();
                with_desk(app, move |desk| desk.press(&hotkey));
            }
        };
        match shortcuts.on_shortcut(key, press) {
            Ok(()) => {
                registered.insert(id, key);
                refused.remove(&id);
            }
            Err(error) if refused.insert(id) => {
                tracing::warn!(%error, %hotkey, "the system did not give the desk a hotkey");
            }
            Err(_) => {}
        }
    }
    registered.keys().eq(wanted.keys())
}

/// The system's shortcut for `hotkey`. The plugin reads hotkeys as the desk writes them, with
/// `CmdOrCtrl` as Command on macOS and Ctrl elsewhere, but calls Meta `Super`.
fn shortcut(hotkey: &Hotkey) -> Option<Shortcut> {
    let written = hotkey.to_string();
    let parts = written
        .split('+')
        .map(|part| if part == "Meta" { "Super" } else { part });
    Shortcut::from_str(&parts.collect::<Vec<_>>().join("+")).ok()
}

#[cfg(test)]
mod tests {
    use qordia_manifest::hotkey_keys;
    use tauri_plugin_global_shortcut::{Code, Modifiers};

    use super::*;

    fn parse(raw: &str) -> Hotkey {
        Hotkey::parse(raw, "hotkey").unwrap()
    }

    #[test]
    fn hotkeys_become_the_systems_shortcuts() {
        let ctrl = |code| Shortcut::new(Some(Modifiers::CONTROL), code);
        assert_eq!(shortcut(&parse("Ctrl+Space")), Some(ctrl(Code::Space)));
        assert_eq!(shortcut(&parse("Ctrl+k")), Some(ctrl(Code::KeyK)));
        assert_eq!(shortcut(&parse("Ctrl+7")), Some(ctrl(Code::Digit7)));
        let meta = Shortcut::new(Some(Modifiers::SUPER | Modifiers::ALT), Code::ArrowUp);
        assert_eq!(shortcut(&parse("Alt+Meta+Up")), Some(meta));
        let f24 = Shortcut::new(None, Code::F24);
        assert_eq!(shortcut(&parse("F24")), Some(f24));
        let either = if cfg!(target_os = "macos") {
            Modifiers::SUPER
        } else {
            Modifiers::CONTROL
        };
        let shifted = Shortcut::new(Some(either | Modifiers::SHIFT), Code::PageDown);
        assert_eq!(shortcut(&parse("CmdOrCtrl+Shift+PageDown")), Some(shifted));
    }

    #[test]
    fn every_key_a_hotkey_can_use_is_a_key_of_the_system() {
        let keys: BTreeSet<u32> = hotkey_keys()
            .map(|key| {
                let hotkey = parse(&format!("Ctrl+{key}"));
                let key = shortcut(&hotkey).unwrap_or_else(|| panic!("no shortcut for {hotkey}"));
                key.id()
            })
            .collect();
        assert_eq!(keys.len(), hotkey_keys().count());
    }
}
