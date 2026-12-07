//! What the host reports about app windows. The event loop and the workers that build windows
//! only note which windows have news; one thread then looks at them and reports to the runtime.
//! So reports come in order, a window dragged across the screen reports at most once a frame,
//! and the event loop never waits for the desktop agent.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use qordia_core::{InstanceId, lock};
use qordia_windows::{Corner, HostError, HostEvent, Kind, Size, WindowState};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::host::dpi;
use crate::{desk, page_of, pages, window_of};

/// How long news gathers before it is reported: a frame at 60 Hz.
const FRAME: Duration = Duration::from_millis(16);

/// What happened to a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum News {
    Opened,
    OpenFailed(HostError),
    /// It moved, changed size, or gained or lost the keyboard.
    Changed,
    Closed,
    /// The user closed a module's window, which stays open.
    CloseRequested,
}

/// News not yet reported, oldest first: at most one [`News::Changed`] for each window, and one
/// of each other kind.
#[derive(Debug, Default)]
struct Pending {
    news: Vec<(InstanceId, News)>,
    /// The window with the keyboard. Tauri's own `is_focused` is false while its webview has it.
    focused: Option<InstanceId>,
}

#[derive(Debug, Default)]
pub(crate) struct Reports {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Reports {
    pub(crate) fn add(&self, instance: InstanceId, news: News) {
        self.update(|pending| pending.add(instance, news));
    }

    /// Notes that the window of `instance` gained or lost the keyboard.
    pub(crate) fn focus(&self, instance: InstanceId, focused: bool) {
        self.update(|pending| {
            if focused {
                pending.focused = Some(instance.clone());
            } else if pending.focused.as_ref() == Some(&instance) {
                pending.focused = None;
            }
            pending.add(instance, News::Changed);
        });
    }

    fn update(&self, change: impl FnOnce(&mut Pending)) {
        change(&mut lock(&self.pending));
        self.ready.notify_one();
    }

    /// Waits for news, and takes it all.
    fn take(&self) -> Pending {
        let wait = self
            .ready
            .wait_while(lock(&self.pending), |p| p.news.is_empty());
        let mut pending = wait.unwrap_or_else(PoisonError::into_inner);
        Pending {
            news: std::mem::take(&mut pending.news),
            focused: pending.focused.clone(),
        }
    }
}

impl Pending {
    fn add(&mut self, instance: InstanceId, news: News) {
        let entry = (instance, news);
        if !self.news.contains(&entry) {
            self.news.push(entry);
        }
    }
}

/// Starts the thread that reports to the runtime `app` manages, for as long as the app runs.
pub(crate) fn start<R: Runtime>(app: AppHandle<R>) -> std::io::Result<()> {
    let reports = Arc::new(Reports::default());
    app.manage(Arc::clone(&reports));
    let reporting = move || {
        loop {
            let Pending { news, focused } = reports.take();
            for (instance, news) in news {
                let has_focus = focused.as_ref() == Some(&instance);
                report(&app, &instance, news, has_focus);
            }
            thread::sleep(FRAME);
        }
    };
    let thread = thread::Builder::new().name("qordia-reports".to_owned());
    thread.spawn(reporting).map(drop)
}

fn report<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId, news: News, focused: bool) {
    let Some(runtime) = desk(app) else {
        tracing::warn!(%instance, ?news, "no runtime to report a window to");
        return;
    };
    let closed = news == News::Closed;
    for event in events(app, instance, news, focused) {
        if let Err(error) = runtime.on_host_event(&event) {
            tracing::warn!(%error, ?event, "window report rejected");
        }
    }
    if closed {
        pages::gone(app, instance);
    }
}

/// `news` as reports to the runtime. None for a window that has gone since, which has more news.
fn events<R: Runtime>(
    app: &AppHandle<R>,
    instance: &InstanceId,
    news: News,
    focused: bool,
) -> Vec<HostEvent> {
    let instance = instance.clone();
    let window = window_of(app, &instance);
    match (news, window) {
        (News::Closed, _) => vec![HostEvent::Closed(instance)],
        (News::CloseRequested, _) => vec![HostEvent::CloseRequested(instance)],
        (News::OpenFailed(reason), _) => vec![HostEvent::OpenFailed { instance, reason }],
        (_, None) => Vec::new(),
        (News::Opened, Some(window)) => {
            let opened = |state| HostEvent::Opened { instance, state };
            place(&window, focused).map(opened).into_iter().collect()
        }
        (News::Changed, Some(window)) => {
            let focus = HostEvent::Focused {
                instance: instance.clone(),
                focused,
            };
            // A minimised window keeps the place it had, even if it is restored meanwhile.
            let shown = || !window.is_minimized().unwrap_or(true);
            let placed = shown().then(|| place(&window, focused)).flatten();
            let Some(state) = placed.filter(|_| shown()) else {
                return vec![focus];
            };
            let moved = HostEvent::Moved {
                instance: instance.clone(),
                corner: state.corner,
            };
            let resized = HostEvent::Resized {
                instance,
                size: state.size,
                maximised: state.maximised,
            };
            vec![moved, resized, focus]
        }
    }
}

/// Where `window` is and whether it is maximised, unless it has just gone.
fn place<R: Runtime>(window: &WebviewWindow<R>, focused: bool) -> Option<WindowState> {
    let scale = window.scale_factor().ok()?;
    let corner = window.outer_position().ok()?;
    let size = window.inner_size().ok()?.to_logical(scale);
    let corner = Corner {
        x: corner.x,
        y: corner.y,
        dpi: dpi(scale),
    };
    let kind = page_of(window.label()).map_or(Kind::App, |(kind, _)| kind);
    Some(WindowState {
        corner,
        size: Size::nearest(kind, size.width, size.height),
        maximised: window.is_maximized().unwrap_or(false),
        focused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::fakes::SequentialIdGen;

    #[test]
    fn a_window_that_keeps_changing_is_looked_at_once() {
        let (reports, ids) = (Reports::default(), SequentialIdGen::new());
        let (a, b) = (InstanceId::generate(&ids), InstanceId::generate(&ids));
        for _ in 0..100 {
            reports.add(a.clone(), News::Changed);
        }
        reports.add(b.clone(), News::Opened);
        reports.add(a.clone(), News::Closed);
        let news = [
            (a.clone(), News::Changed),
            (b, News::Opened),
            (a, News::Closed),
        ];
        assert_eq!(reports.take().news, news);
    }

    #[test]
    fn the_keyboard_is_with_the_window_that_gained_it_last() {
        let (reports, ids) = (Reports::default(), SequentialIdGen::new());
        let (a, b) = (InstanceId::generate(&ids), InstanceId::generate(&ids));
        reports.focus(a.clone(), true);
        reports.focus(b.clone(), true);
        reports.focus(a, false);
        assert_eq!(reports.take().focused, Some(b.clone()));
        reports.focus(b, false);
        assert_eq!(reports.take().focused, None);
    }
}
