//! Monitors, which windows are on them, and where windows go once they have changed.

use core::cmp::Reverse;

use qordia_types::monitor_v1 as wire;
use qordia_types::workspace_v1::{Bounds, SavedMonitor};

use crate::geometry::{Corner, Size, logical, physical};
use crate::host::{Kind, WindowState};

/// The height of a title bar, in logical pixels.
const TITLE: u32 = 30;
/// How much of a title bar the user needs to take hold of a window, in logical pixels.
const GRIP: u32 = 100;

/// A part of the desktop, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// Its left edge.
    pub x: i32,
    /// Its top edge.
    pub y: i32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

impl Area {
    /// Where a window is, from its `corner` and the `size` of its content.
    fn of(corner: Corner, size: Size) -> Self {
        Self {
            x: corner.x,
            y: corner.y,
            width: pixels(size.width(), corner.dpi),
            height: pixels(size.height().saturating_add(TITLE), corner.dpi),
        }
    }

    /// The width and height of the part it shares with `other`.
    fn shared(self, other: Self) -> (i64, i64) {
        let edges =
            |start: i32, length: u32| (i64::from(start), i64::from(start) + i64::from(length));
        let shared = |(a, b): (i64, i64), (c, d): (i64, i64)| (b.min(d) - a.max(c)).max(0);
        (
            shared(edges(self.x, self.width), edges(other.x, other.width)),
            shared(edges(self.y, self.height), edges(other.y, other.height)),
        )
    }
}

/// A monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// The system's name for it.
    pub name: Option<String>,
    /// All of it.
    pub area: Area,
    /// What the taskbar leaves of it.
    pub work: Area,
    /// Its pixels per inch, as the system scales it: 96 for no scaling.
    pub dpi: u32,
}

impl Monitor {
    /// The place in its work area nearest to `corner` where a window of `size` fits, made smaller if
    /// it does not.
    fn fit(&self, corner: Corner, size: Size) -> (Corner, Size) {
        let room =
            |pixels: u32| u32::try_from(logical(pixels.into(), self.dpi)).unwrap_or(u32::MAX);
        let width = size.width().min(room(self.work.width));
        let height = size
            .height()
            .min(room(self.work.height).saturating_sub(TITLE));
        let size = Size::nearest(Kind::App, width, height);
        let window = Area::of(
            Corner {
                dpi: self.dpi,
                ..corner
            },
            size,
        );
        let within = |at: i32, length: u32, start: i32, room: u32| {
            let last = start.saturating_add_unsigned(room.saturating_sub(length));
            at.clamp(start, last)
        };
        let corner = Corner {
            x: within(corner.x, window.width, self.work.x, self.work.width),
            y: within(corner.y, window.height, self.work.y, self.work.height),
            dpi: self.dpi,
        };
        (corner, size)
    }

    /// The monitor as a window at `dpi` sees it: in logical pixels at that window's scale, which
    /// is how the window system reads the logical positions that window is moved to.
    #[must_use]
    pub fn seen_at(&self, dpi: u32) -> wire::Monitor {
        let rect = |area: Area| wire::Rect {
            x: logical(area.x.into(), dpi),
            y: logical(area.y.into(), dpi),
            width: logical(area.width.into(), dpi),
            height: logical(area.height.into(), dpi),
        };
        wire::Monitor {
            name: self.name.clone(),
            area: rect(self.area),
            work: rect(self.work),
            dpi: self.dpi.into(),
        }
    }

    fn saved(&self) -> SavedMonitor {
        SavedMonitor {
            name: self.name.clone(),
            x: self.area.x.into(),
            y: self.area.y.into(),
            width: self.area.width.into(),
            height: self.area.height.into(),
            dpi: self.dpi.into(),
        }
    }
}

/// The monitor that has most of `window`, and where the window is on it. `None` without monitors.
#[must_use]
pub fn locate(window: &WindowState, monitors: &[Monitor]) -> Option<(SavedMonitor, Bounds)> {
    let monitor = nearest(window, monitors)?;
    let along = |at: i32, start: i32| logical(i64::from(at) - i64::from(start), monitor.dpi);
    let bounds = Bounds {
        x: along(window.corner.x, monitor.area.x),
        y: along(window.corner.y, monitor.area.y),
        width: window.size.width().into(),
        height: window.size.height().into(),
    };
    Some((monitor.saved(), bounds))
}

/// Where a window goes that was at `bounds` on the monitor `saved`: there, or else within the work
/// area of the monitor that takes its place. `None` without monitors.
#[must_use]
pub fn restore(
    saved: &SavedMonitor,
    bounds: &Bounds,
    monitors: &[Monitor],
) -> Option<(Corner, Size)> {
    let same = monitors.iter().find(|monitor| {
        let now = monitor.saved();
        (now.x, now.y, now.width, now.height) == (saved.x, saved.y, saved.width, saved.height)
    });
    let named = || {
        monitors
            .iter()
            .find(|monitor| saved.name.is_some() && monitor.name == saved.name)
    };
    let monitor = same.or_else(named).or_else(|| monitors.first())?;
    let along = |start: i32, offset: i64| start.saturating_add(physical(offset, monitor.dpi));
    let corner = Corner {
        x: along(monitor.area.x, bounds.x),
        y: along(monitor.area.y, bounds.y),
        dpi: monitor.dpi,
    };
    let axis = |length: i64| u32::try_from(length.max(0)).unwrap_or(u32::MAX);
    let size = Size::nearest(Kind::App, axis(bounds.width), axis(bounds.height));
    let unchanged = same.is_some_and(|monitor| i64::from(monitor.dpi) == saved.dpi);
    if unchanged
        && monitors
            .iter()
            .any(|monitor| in_reach(corner, size, monitor.work))
    {
        return Some((corner, size));
    }
    Some(monitor.fit(corner, size))
}

/// Where `window` goes so the user can reach it, if they cannot. A maximised window is the
/// system's to place, so it stays while its title bar lies on a monitor, even where the work area
/// no longer reaches, as under a strip a program keeps there.
#[must_use]
pub fn bring_back(window: &WindowState, monitors: &[Monitor]) -> Option<Corner> {
    let bounds = |monitor: &Monitor| {
        if window.maximised {
            monitor.area
        } else {
            monitor.work
        }
    };
    let (corner, size) = (window.corner, window.size);
    if monitors
        .iter()
        .any(|monitor| in_reach(corner, size, bounds(monitor)))
    {
        return None;
    }
    let (corner, _) = nearest(window, monitors)?.fit(window.corner, window.size);
    Some(corner)
}

/// Where a window maximised at `outer` goes to fill `work`, the work area of its monitor, as the
/// system fills it, if it does not. Its frame, as much as `outer` is wider than the `inner_width`
/// within, hangs evenly over each edge of the work area. For a system that does not fit maximised
/// windows to a new work area itself (ADR 0010).
#[must_use]
pub fn fitted(outer: Area, inner_width: u32, work: Area) -> Option<Area> {
    let over = outer.width.saturating_sub(inner_width) / 2;
    let wider = |length: u32| length.saturating_add(over.saturating_mul(2));
    let before = |start: i32| start.saturating_sub_unsigned(over);
    let fits = Area {
        x: before(work.x),
        y: before(work.y),
        width: wider(work.width),
        height: wider(work.height),
    };
    (outer != fits).then_some(fits)
}

/// The monitor that has most of `window`, or else the first.
fn nearest<'a>(window: &WindowState, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    let area = Area::of(window.corner, window.size);
    monitors.iter().min_by_key(|monitor| {
        let (width, height) = monitor.area.shared(area);
        Reverse(width.saturating_mul(height))
    })
}

/// Whether the user can take hold of a window by its title bar within `bounds`. The top of a
/// maximised window is a little above its monitor.
fn in_reach(corner: Corner, size: Size, bounds: Area) -> bool {
    let title = Area {
        height: pixels(TITLE, corner.dpi),
        ..Area::of(corner, size)
    };
    let (width, height) = bounds.shared(title);
    width >= i64::from(pixels(GRIP, corner.dpi)) && height * 2 >= i64::from(title.height)
}

/// A length of logical pixels in physical ones, at `dpi`.
pub(crate) fn pixels(length: u32, dpi: u32) -> u32 {
    physical(length.into(), dpi).unsigned_abs()
}

#[cfg(test)]
mod tests;
