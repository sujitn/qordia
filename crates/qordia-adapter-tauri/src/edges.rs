//! Strips along an edge of the primary monitor that module windows keep, as app bars of the
//! Windows shell (ADR 0010). Elsewhere no window keeps one. The app bars live on the main thread,
//! which owns the windows, so nothing else touches them while the shell is asked about one.

use std::collections::BTreeMap;
use std::sync::Mutex;

use qordia_core::{InstanceId, lock};
use qordia_windows::Strip;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

/// The strips the windows are to keep, and the app bars of those that keep one.
#[derive(Default)]
pub(crate) struct Edges {
    /// The strip each window is to keep, as last asked. The main thread applies it, so a request
    /// made there, which runs at once, and those that were waiting for it end as asked last.
    wanted: Mutex<BTreeMap<InstanceId, Strip>>,
    /// The app bar of each window that keeps a strip. Only the main thread holds it.
    bars: Mutex<BTreeMap<InstanceId, Bar>>,
}

#[cfg(windows)]
type Bar = qordia_sys_windows::AppBar;
#[cfg(not(windows))]
type Bar = ();

/// Notes that the window of `instance` is to keep `strip`, or on `None` none.
pub(crate) fn want<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId, strip: Option<Strip>) {
    let edges = app.state::<Edges>();
    let mut wanted = lock(&edges.wanted);
    match strip {
        Some(strip) => wanted.insert(instance.clone(), strip),
        None => wanted.remove(instance),
    };
}

/// Gives back the strip the window of `instance` keeps, as it has gone.
pub(crate) fn release<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId) {
    want(app, instance, None);
    let bar = lock(&app.state::<Edges>().bars).remove(instance);
    drop(bar);
}

/// Gives back every strip, as the desk ends.
pub(crate) fn release_all<R: Runtime>(app: &AppHandle<R>) {
    let edges = app.state::<Edges>();
    lock(&edges.wanted).clear();
    let bars = core::mem::take(&mut *lock(&edges.bars));
    drop(bars);
}

/// Has `window`, of `instance`, keep the strip it is to keep and go there, or give its strip
/// back. It logs what fails, and then keeps none: the window shows or hides all the same.
pub(crate) fn apply<R: Runtime>(window: &WebviewWindow<R>, instance: &InstanceId) {
    let app = window.app_handle();
    let edges = app.state::<Edges>();
    let wanted = lock(&edges.wanted).get(instance).copied();
    let Some(strip) = wanted else {
        return release(app, instance);
    };
    if let Err(error) = keep(window, instance, strip) {
        tracing::warn!(%instance, %error, "cannot keep an edge of the screen");
        want(app, instance, None);
    }
}

#[cfg(not(windows))]
const fn keep<R: Runtime>(_: &WebviewWindow<R>, _: &InstanceId, _: Strip) -> tauri::Result<()> {
    Ok(())
}

/// Registers `window` as an app bar, or again if the shell has forgotten it, has it keep `strip`
/// on the primary monitor, and puts the window where the shell grants. A bar the shell does not
/// answer about is given back.
#[cfg(windows)]
fn keep<R: Runtime>(
    window: &WebviewWindow<R>,
    instance: &InstanceId,
    strip: Strip,
) -> tauri::Result<()> {
    use qordia_sys_windows::AppBar;
    use tauri::{PhysicalPosition, PhysicalSize};

    let refused =
        |what: &str| -> tauri::Error { std::io::Error::other(format!("the shell {what}")).into() };
    let primary = window.primary_monitor()?;
    let primary = crate::host::monitor(&primary.ok_or_else(|| refused("lists no monitor"))?);
    let edges = window.state::<Edges>();
    let held = lock(&edges.bars).remove(instance);
    let bar = match held {
        Some(bar) => {
            if bar.renew() {
                tracing::info!(%instance, "the shell had forgotten an edge, so it keeps it again");
            }
            bar
        }
        None => {
            AppBar::new(window.hwnd()?.0.addr()).ok_or_else(|| refused("refused an app bar"))?
        }
    };
    let granted = place(&bar, strip, &primary).ok_or_else(|| refused("did not answer"))?;
    lock(&edges.bars).insert(instance.clone(), bar);
    window.set_position(PhysicalPosition::new(granted.x, granted.y))?;
    window.set_size(PhysicalSize::new(granted.width, granted.height))
}

/// Asks the shell for `strip` all along its edge of `primary`, keeps its depth from where the
/// shell puts it, and answers where the shell grants.
#[cfg(windows)]
fn place(
    bar: &qordia_sys_windows::AppBar,
    strip: Strip,
    primary: &qordia_windows::Monitor,
) -> Option<qordia_windows::Area> {
    use qordia_windows::along;

    let (edge, depth) = (sys_edge(strip.edge()), strip.depth(primary));
    let moved = bar.query(edge, rect(along(primary.area, strip.edge(), depth)))?;
    let kept = rect(along(area(moved), strip.edge(), depth));
    bar.set(edge, kept).map(area)
}

#[cfg(windows)]
const fn sys_edge(edge: qordia_types::reserved_edge_v1::Edge) -> qordia_sys_windows::Edge {
    use qordia_sys_windows::Edge;
    use qordia_types::reserved_edge_v1::Edge as Wire;
    match edge {
        Wire::Left => Edge::Left,
        Wire::Top => Edge::Top,
        Wire::Right => Edge::Right,
        Wire::Bottom => Edge::Bottom,
    }
}

#[cfg(windows)]
fn rect(area: qordia_windows::Area) -> qordia_sys_windows::Rect {
    let end = |start: i32, length: u32| start.saturating_add_unsigned(length);
    qordia_sys_windows::Rect {
        left: area.x,
        top: area.y,
        right: end(area.x, area.width),
        bottom: end(area.y, area.height),
    }
}

#[cfg(windows)]
fn area(rect: qordia_sys_windows::Rect) -> qordia_windows::Area {
    let length = |start: i32, end: i32| end.saturating_sub(start).max(0).unsigned_abs();
    qordia_windows::Area {
        x: rect.left,
        y: rect.top,
        width: length(rect.left, rect.right),
        height: length(rect.top, rect.bottom),
    }
}
