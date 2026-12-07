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
    if unchanged && in_reach(corner, size, monitors) {
        return Some((corner, size));
    }
    Some(monitor.fit(corner, size))
}

/// Where `window` goes so the user can reach it, if they cannot.
#[must_use]
pub fn bring_back(window: &WindowState, monitors: &[Monitor]) -> Option<Corner> {
    if in_reach(window.corner, window.size, monitors) {
        return None;
    }
    let (corner, _) = nearest(window, monitors)?.fit(window.corner, window.size);
    Some(corner)
}

/// The monitor that has most of `window`, or else the first.
fn nearest<'a>(window: &WindowState, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    let area = Area::of(window.corner, window.size);
    monitors.iter().min_by_key(|monitor| {
        let (width, height) = monitor.area.shared(area);
        Reverse(width.saturating_mul(height))
    })
}

/// Whether the user can take hold of a window by its title bar. The top of a maximised window is
/// a little above its monitor.
fn in_reach(corner: Corner, size: Size, monitors: &[Monitor]) -> bool {
    let title = Area {
        height: pixels(TITLE, corner.dpi),
        ..Area::of(corner, size)
    };
    monitors.iter().any(|monitor| {
        let (width, height) = monitor.work.shared(title);
        width >= i64::from(pixels(GRIP, corner.dpi)) && height * 2 >= i64::from(title.height)
    })
}

/// A length of logical pixels in physical ones, at `dpi`.
pub(crate) fn pixels(length: u32, dpi: u32) -> u32 {
    physical(length.into(), dpi).unsigned_abs()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn monitor(name: &str, x: i32, y: i32, (width, height): (u32, u32), dpi: u32) -> Monitor {
        let area = Area {
            x,
            y,
            width,
            height,
        };
        let work = Area {
            height: height - pixels(40, dpi),
            ..area
        };
        Monitor {
            name: Some(name.to_owned()),
            area,
            work,
            dpi,
        }
    }

    fn window(x: i32, y: i32, dpi: u32, width: u32, height: u32) -> WindowState {
        WindowState {
            corner: Corner { x, y, dpi },
            size: Size::nearest(Kind::App, width, height),
            focused: false,
        }
    }

    fn restored(window: &WindowState, before: &[Monitor], after: &[Monitor]) -> WindowState {
        let (monitor, bounds) = locate(window, before).unwrap();
        let (corner, size) = restore(&monitor, &bounds, after).unwrap();
        WindowState {
            corner,
            size,
            ..*window
        }
    }

    #[test]
    fn a_window_sees_a_monitor_in_logical_pixels_at_the_windows_own_scale() {
        let wide = monitor("wide", -3840, 0, (3840, 2160), 192);
        let at_150 = wide.seen_at(144);
        assert_eq!((at_150.area.x, at_150.area.width), (-2560, 2560));
        let wide = wide.seen_at(192);
        let rect = |x, y, width, height| wire::Rect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(wide.area, rect(-1920, 0, 1920, 1080));
        assert_eq!(wide.work, rect(-1920, 0, 1920, 1040));
        assert_eq!((wide.name.as_deref(), wide.dpi), (Some("wide"), 192));
    }

    #[test]
    fn windows_come_back_where_they_were() {
        let monitors = [
            monitor("main", 0, 0, (1920, 1080), 96),
            monitor("left", -2560, -200, (2560, 1440), 144),
        ];
        for window in [
            window(100, 100, 96, 800, 600),
            window(-2000, 300, 144, 800, 600),
            // Snapped to the left half: the system counts an invisible border.
            window(-7, 0, 96, 960, 1010),
            // Maximised.
            window(-8, -8, 96, 1920, 1010),
            // Across both monitors, and partly below the edge.
            window(-300, 700, 96, 1000, 900),
        ] {
            assert_eq!(restored(&window, &monitors, &monitors), window);
            assert_eq!(bring_back(&window, &monitors), None);
        }
    }

    #[test]
    fn a_window_fits_on_a_monitor_that_scales_differently_now() {
        let before = [monitor("main", 0, 0, (1920, 1080), 96)];
        let after = [monitor("main", 0, 0, (1920, 1080), 144)];
        let there = restored(&window(50, 50, 96, 1800, 900), &before, &after);
        assert_eq!(there, window(0, 0, 144, 1280, 650));
    }

    #[test]
    fn a_window_keeps_its_place_on_a_monitor_that_moved() {
        let before = [
            monitor("main", 0, 0, (1920, 1080), 96),
            monitor("side", 1920, 0, (1920, 1080), 96),
        ];
        let after = [
            monitor("main", 0, 0, (1920, 1080), 96),
            monitor("side", -2560, 0, (2560, 1440), 192),
        ];
        let there = restored(&window(2020, 50, 96, 800, 600), &before, &after);
        assert_eq!(there, window(-2560 + 200, 100, 192, 800, 600));
    }

    #[test]
    fn a_window_of_a_monitor_that_is_gone_fits_on_the_first() {
        let main = monitor("main", 0, 0, (1280, 720), 96);
        let before = [main.clone(), monitor("side", 1280, 0, (3840, 2160), 96)];
        let after = [main];
        let moved = restored(&window(1280 + 3000, 1800, 96, 700, 300), &before, &after);
        assert_eq!(moved, window(580, 350, 96, 700, 300));
        let shrunk = restored(&window(1280, 0, 96, 3840, 2000), &before, &after);
        assert_eq!(shrunk, window(0, 0, 96, 1280, 650));
        let lost = window(1280 + 3000, 1800, 96, 700, 300);
        assert_eq!(bring_back(&lost, &before), None);
        assert_eq!(bring_back(&lost, &after), Some(moved.corner));
        assert_eq!(bring_back(&lost, &[]), None);
    }

    prop_compose! {
        fn any_monitor()(
            x in -20_000..20_000, y in -20_000..20_000,
            width in 1024_u32..8000, height in 768_u32..5000, dpi in 96_u32..=240,
        ) -> Monitor {
            monitor("any", x, y, (width, height), dpi)
        }
    }

    prop_compose! {
        fn any_window()(
            x in -20_000..20_000, y in -20_000..20_000, dpi in 96_u32..=240,
            width in 200_u32..9000, height in 150_u32..6000,
        ) -> WindowState {
            window(x, y, dpi, width, height)
        }
    }

    proptest! {
        #[test]
        fn no_saved_window_comes_back_out_of_reach(
            monitors in prop::collection::vec(any_monitor(), 1..4),
            saved in any_monitor(),
            (x, y) in any::<(i64, i64)>(),
            (width, height) in any::<(i64, i64)>(),
        ) {
            let bounds = Bounds { x, y, width, height };
            let gone = saved.saved();
            for saved in [gone, monitors[0].saved()] {
                let (corner, size) = restore(&saved, &bounds, &monitors).unwrap();
                prop_assert!(in_reach(corner, size, &monitors), "{corner:?} {size:?}");
            }
        }

        #[test]
        fn every_window_can_be_reached_after_the_monitors_change(
            monitors in prop::collection::vec(any_monitor(), 1..4),
            window in any_window(),
        ) {
            if let Some(corner) = bring_back(&window, &monitors) {
                prop_assert!(in_reach(corner, window.size, &monitors), "{corner:?}");
            }
        }

        #[test]
        fn a_window_stays_put_however_often_it_is_restored(
            monitor in any_monitor(),
            window in any_window(),
        ) {
            let monitors = [monitor];
            // Moving it into reach may leave it between two logical pixels. After that it stays.
            let moved = restored(&window, &monitors, &monitors);
            let settled = restored(&moved, &monitors, &monitors);
            prop_assert_eq!(restored(&settled, &monitors, &monitors), settled);
        }
    }
}
