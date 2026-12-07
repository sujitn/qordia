//! Where windows come back to as monitors change, and whether the user can reach them.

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
        maximised: false,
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
        WindowState {
            maximised: true,
            ..window(-8, -8, 96, 1920, 1010)
        },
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

#[test]
fn a_maximised_window_stays_under_a_strip_but_not_on_a_monitor_that_is_gone() {
    let main = monitor("main", 0, 0, (1920, 1080), 96);
    let under = [Monitor {
        work: Area {
            y: 56,
            height: 1080 - 56 - 40,
            ..main.work
        },
        ..main.clone()
    }];
    let maximised = WindowState {
        maximised: true,
        ..window(-8, -8, 96, 1920, 1010)
    };
    assert_eq!(bring_back(&maximised, &under), None);
    let normal = WindowState {
        maximised: false,
        ..maximised
    };
    let below = Corner {
        x: 0,
        y: 56,
        dpi: 96,
    };
    assert_eq!(bring_back(&normal, &under), Some(below));
    let beside = WindowState {
        corner: Corner {
            x: 1920 - 8,
            ..maximised.corner
        },
        ..maximised
    };
    assert!(bring_back(&beside, &[main]).is_some());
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
        width in 200_u32..9000, height in 150_u32..6000, maximised in any::<bool>(),
    ) -> WindowState {
        WindowState { maximised, ..window(x, y, dpi, width, height) }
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
            prop_assert!(monitors.iter().any(|monitor| in_reach(corner, size, monitor.work)), "{corner:?} {size:?}");
        }
    }

    #[test]
    fn every_window_can_be_reached_after_the_monitors_change(
        monitors in prop::collection::vec(any_monitor(), 1..4),
        window in any_window(),
    ) {
        if let Some(corner) = bring_back(&window, &monitors) {
            prop_assert!(monitors.iter().any(|monitor| in_reach(corner, window.size, monitor.work)), "{corner:?}");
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

/// The primary monitor of a desk at 150%, as measured on Windows: its work area whole, under a
/// strip along the top, and a maximised window's frame of 11 px on each side.
const WHOLE: Area = Area {
    x: 0,
    y: 0,
    width: 3840,
    height: 2088,
};
const UNDER_STRIP: Area = Area {
    x: 0,
    y: 78,
    width: 3840,
    height: 2010,
};

const fn maximised(work: Area) -> Area {
    Area {
        x: work.x - 11,
        y: work.y - 11,
        width: work.width + 22,
        height: work.height + 22,
    }
}

#[test]
fn a_maximised_window_is_fitted_only_where_it_does_not_fill_the_work_area() {
    let inner = WHOLE.width;
    // As the system fits it.
    assert_eq!(fitted(maximised(UNDER_STRIP), inner, UNDER_STRIP), None);
    assert_eq!(fitted(maximised(WHOLE), inner, WHOLE), None);
    // Left over the strip as it appears, or short of the edge as it goes.
    let under = Some(maximised(UNDER_STRIP));
    assert_eq!(fitted(maximised(WHOLE), inner, UNDER_STRIP), under);
    assert_eq!(
        fitted(maximised(UNDER_STRIP), inner, WHOLE),
        Some(maximised(WHOLE))
    );
    // Moved down, as by another program.
    let moved = Area {
        y: 167,
        height: 1932,
        ..maximised(UNDER_STRIP)
    };
    assert_eq!(fitted(moved, inner, UNDER_STRIP), under);
}

#[test]
fn a_window_without_a_frame_fills_the_work_area_exactly() {
    assert_eq!(fitted(UNDER_STRIP, UNDER_STRIP.width, UNDER_STRIP), None);
    assert_eq!(fitted(WHOLE, WHOLE.width, UNDER_STRIP), Some(UNDER_STRIP));
}

prop_compose! {
    fn any_area()(
        x in -20_000..20_000, y in -20_000..20_000, width in 1_u32..9000, height in 1_u32..6000,
    ) -> Area {
        Area { x, y, width, height }
    }
}

proptest! {
    #[test]
    fn a_window_once_fitted_is_left(work in any_area(), outer in any_area(), frame in 0_u32..64) {
        let inner = outer.width.saturating_sub(frame * 2);
        if let Some(fits) = fitted(outer, inner, work) {
            prop_assert_eq!(fitted(fits, work.width, work), None);
        }
    }
}
