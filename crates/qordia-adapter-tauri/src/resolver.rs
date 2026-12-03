//! The built-in intent resolver: a window that asks the user which app should handle an
//! intent, when the desktop agent leaves the choice to them. Each app window waits for at most
//! one choice, so one app never cancels another's. It becomes a module in M6.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use qordia_core::{InstanceId, Limit, lock};
use qordia_runtime::IntentChoice;
use serde::Serialize;
use tauri::async_runtime::{Receiver, Sender, channel};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

use crate::host::opened;

/// How every resolver window's label starts: `resolver-<n>`.
pub(crate) const RESOLVER: &str = "resolver-";

/// The choices users have yet to make, by the app instance that asked.
#[derive(Debug, Default)]
pub(crate) struct Choosing(Mutex<Waiting>);

#[derive(Debug, Default)]
struct Waiting {
    begun: u64,
    pending: BTreeMap<InstanceId, Pending>,
}

#[derive(Debug)]
struct Pending {
    label: String,
    answer: Sender<usize>,
}

/// A choice begun: its window's label, where the index of the user's pick arrives (or
/// nothing, once the choice is cancelled), and the window of the choice it cancelled.
#[derive(Debug)]
pub(crate) struct Begun {
    pub(crate) label: String,
    pub(crate) answer: Receiver<usize>,
    pub(crate) replaced: Option<String>,
}

impl Choosing {
    /// Begins a choice for the app instance `caller`, cancelling the one it waits for.
    pub(crate) fn begin(&self, caller: InstanceId) -> Begun {
        let (answer, receiver) = channel(1);
        let mut waiting = self.waiting();
        waiting.begun = waiting.begun.wrapping_add(1);
        let label = format!("{RESOLVER}{}", waiting.begun);
        let pending = Pending {
            label: label.clone(),
            answer,
        };
        let replaced = waiting.pending.insert(caller, pending).map(|old| old.label);
        debug_assert!(
            waiting.pending.len() <= Limit::Windows.max(),
            "one choice per app window"
        );
        Begun {
            label,
            answer: receiver,
            replaced,
        }
    }

    /// Ends the choice shown in the window `label` with the user's pick, or cancels it with
    /// `None`. A choice no longer waiting is left alone.
    pub(crate) fn end(&self, label: &str, picked: Option<usize>) {
        let mut waiting = self.waiting();
        let caller = waiting.pending.iter().find(|(_, p)| p.label == label);
        let Some(caller) = caller.map(|(caller, _)| caller.clone()) else {
            return;
        };
        let pending = waiting.pending.remove(&caller);
        tracing::info!(label, ?picked, "intent resolver answered");
        if let (Some(pending), Some(index)) = (pending, picked)
            && pending.answer.try_send(index).is_err()
        {
            tracing::debug!(label, "the app that asked for a choice has stopped waiting");
        }
    }

    /// Whether the window `label` shows a choice still waiting.
    pub(crate) fn waits(&self, label: &str) -> bool {
        self.waiting().pending.values().any(|p| p.label == label)
    }

    /// Cancels the choice `caller` waits for, if any, as its page has gone or reloaded.
    /// Returns the label of the window that shows it.
    pub(crate) fn cancel(&self, caller: &InstanceId) -> Option<String> {
        self.waiting().pending.remove(caller).map(|p| p.label)
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        lock(&self.0)
    }
}

/// One choice, as the resolver page shows it.
#[derive(Debug, Serialize)]
struct Shown<'a> {
    label: &'a str,
    title: &'a str,
    running: bool,
}

/// Opens the resolver window `label`, showing `choices`, on a worker, because building a
/// window inside an event handler deadlocks on Windows. One that cannot open cancels its
/// choice, and one whose choice was cancelled while it was built closes again.
pub(crate) fn show<R: Runtime>(app: &AppHandle<R>, label: String, choices: &[IntentChoice]) {
    let shown = choices.iter().map(|choice| Shown {
        label: &choice.label,
        title: &choice.title,
        running: choice.instance.is_some(),
    });
    let shown = serde_json::to_string(&shown.collect::<Vec<_>>());
    let script = shown.map(|json| format!("window.__QORDIA_CHOICES__ = {json};"));
    tracing::info!(%label, choices = choices.len(), "intent resolver shown");
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let built = script
            .map_err(|error| error.to_string())
            .and_then(|script| {
                WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("resolver.html".into()))
                    .title("Choose an app")
                    .inner_size(380.0, 440.0)
                    .always_on_top(true)
                    .center()
                    .initialization_script(script)
                    .build()
                    .and_then(|window| opened(&window))
                    .map_err(|error| error.to_string())
            });
        let Some(choosing) = app.try_state::<Choosing>() else {
            return;
        };
        match built {
            Ok(()) if !choosing.waits(&label) => close(&app, &label),
            Ok(()) => {}
            Err(error) => {
                tracing::warn!(%error, "cannot open the intent resolver");
                choosing.end(&label, None);
            }
        }
    });
}

/// Closes the resolver window `label`, if it is still there.
pub(crate) fn close<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(window) = app.get_webview_window(label)
        && let Err(error) = window.close()
    {
        tracing::warn!(%error, label, "cannot close the intent resolver");
    }
}

#[cfg(test)]
mod tests {
    use qordia_core::fakes::SequentialIdGen;

    use super::*;

    fn instance(n: u64) -> InstanceId {
        InstanceId::generate(&SequentialIdGen::starting_at(n))
    }

    #[test]
    fn a_pick_reaches_the_app_that_asked_once() {
        let choosing = Choosing::default();
        let mut begun = choosing.begin(instance(1));
        assert_eq!((begun.label.as_str(), begun.replaced), ("resolver-1", None));
        choosing.end("resolver-1", Some(2));
        choosing.end("resolver-1", Some(0));
        assert_eq!(begun.answer.blocking_recv(), Some(2));
        assert_eq!(begun.answer.blocking_recv(), None, "answered once");
    }

    #[test]
    fn closing_the_resolver_cancels_its_choice() {
        let choosing = Choosing::default();
        let mut begun = choosing.begin(instance(1));
        choosing.end(&begun.label, None);
        assert!(!choosing.waits(&begun.label));
        assert_eq!(begun.answer.blocking_recv(), None);
    }

    #[test]
    fn a_newer_choice_cancels_its_windows_older_one_only() {
        let choosing = Choosing::default();
        let mut first = choosing.begin(instance(1));
        let other = choosing.begin(instance(2));
        let mut second = choosing.begin(instance(1));
        assert_eq!(other.replaced, None);
        assert_eq!(second.replaced.as_deref(), Some("resolver-1"));
        assert_eq!(first.answer.blocking_recv(), None);
        assert!(
            !choosing.waits("resolver-1"),
            "a stale window answers nothing"
        );
        assert!(choosing.waits(&other.label));
        choosing.end(&second.label, Some(0));
        assert_eq!(second.answer.blocking_recv(), Some(0));
    }

    #[test]
    fn a_page_going_cancels_its_choice_only() {
        let choosing = Choosing::default();
        let mut begun = choosing.begin(instance(1));
        assert_eq!(choosing.cancel(&instance(2)), None);
        assert_eq!(choosing.cancel(&instance(1)).as_deref(), Some("resolver-1"));
        assert_eq!(begun.answer.blocking_recv(), None);
    }
}
