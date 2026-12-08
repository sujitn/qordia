//! Strips along an edge of a monitor, which a module's window keeps for itself (ADR 0010).

use qordia_types::reserved_edge_v1::{Edge, ReservedEdge};

use crate::WindowError;
use crate::monitor::{Area, Monitor, pixels};

/// A strip along an edge of the primary monitor that a window keeps for itself, at most
/// [`Strip::MAX_THICKNESS`] logical pixels deep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    edge: Edge,
    thickness: u32,
}

impl Strip {
    /// The deepest strip a window may keep, in logical pixels.
    pub const MAX_THICKNESS: u32 = 400;

    /// The edge it runs along.
    #[must_use]
    pub const fn edge(self) -> Edge {
        self.edge
    }

    /// How deep it is on `monitor`, in physical pixels.
    #[must_use]
    pub fn depth(self, monitor: &Monitor) -> u32 {
        pixels(self.thickness, monitor.dpi)
    }
}

impl TryFrom<ReservedEdge> for Strip {
    type Error = WindowError;

    fn try_from(reserved: ReservedEdge) -> Result<Self, WindowError> {
        let thickness = reserved.thickness.get();
        match u32::try_from(thickness) {
            Ok(thickness) if thickness <= Self::MAX_THICKNESS => Ok(Self {
                edge: reserved.edge,
                thickness,
            }),
            _ => Err(WindowError::ThicknessOutOfRange(thickness)),
        }
    }
}

/// The strip `depth` physical pixels deep along `edge` of `area`, as long as that edge. It runs
/// past the far side of `area` when `area` is shallower, as when the shell has moved a strip's
/// outer side off the taskbar.
#[must_use]
pub fn along(area: Area, edge: Edge, depth: u32) -> Area {
    let far = |start: i32, length: u32| {
        start
            .saturating_add_unsigned(length)
            .saturating_sub_unsigned(depth)
    };
    match edge {
        Edge::Left => Area {
            width: depth,
            ..area
        },
        Edge::Top => Area {
            height: depth,
            ..area
        },
        Edge::Right => Area {
            x: far(area.x, area.width),
            width: depth,
            ..area
        },
        Edge::Bottom => Area {
            y: far(area.y, area.height),
            height: depth,
            ..area
        },
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use proptest::prelude::*;

    use super::*;
    use crate::fakes::monitor;

    const EDGES: [Edge; 4] = [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom];

    fn area() -> impl Strategy<Value = Area> {
        let start = -10_000..10_000_i32;
        let length = 1..10_000_u32;
        (start.clone(), start, length.clone(), length).prop_map(|(x, y, width, height)| Area {
            x,
            y,
            width,
            height,
        })
    }

    proptest! {
        #[test]
        fn a_strip_lies_all_along_its_edge_as_deep_as_asked(
            area in area(),
            edge in prop::sample::select(EDGES.to_vec()),
            depth in 1..2_000_u32,
        ) {
            let strip = along(area, edge, depth);
            let ends = |a: Area| {
                let end = |start: i32, length: u32| i64::from(start) + i64::from(length);
                (end(a.x, a.width), end(a.y, a.height))
            };
            let ((right, bottom), (strip_right, strip_bottom)) = (ends(area), ends(strip));
            let (outer, length) = match edge {
                Edge::Left => ((strip.x.into(), area.x.into()), (strip.y, strip.height, strip.width)),
                Edge::Right => ((strip_right, right), (strip.y, strip.height, strip.width)),
                Edge::Top => ((strip.y.into(), area.y.into()), (strip.x, strip.width, strip.height)),
                Edge::Bottom => ((strip_bottom, bottom), (strip.x, strip.width, strip.height)),
            };
            prop_assert_eq!(outer.0, outer.1, "it shares the outer side");
            let along_edge = match edge {
                Edge::Left | Edge::Right => (area.y, area.height),
                Edge::Top | Edge::Bottom => (area.x, area.width),
            };
            prop_assert_eq!((length.0, length.1), along_edge, "it runs all along the edge");
            prop_assert_eq!(length.2, depth, "it is as deep as asked");
        }
    }

    #[test]
    fn a_strip_moved_off_the_taskbar_keeps_its_depth() {
        // The shell moved the outer side of a left strip of 80 off a left taskbar of 48.
        let moved = Area {
            x: 48,
            y: 0,
            width: 32,
            height: 1080,
        };
        let kept = along(moved, Edge::Left, 80);
        assert_eq!((kept.x, kept.width), (48, 80));
    }

    fn strip(thickness: u64) -> Result<Strip, WindowError> {
        Strip::try_from(ReservedEdge {
            edge: Edge::Left,
            thickness: NonZeroU64::new(thickness).unwrap(),
        })
    }

    #[test]
    fn a_strip_is_at_most_max_thickness_deep() {
        let deepest = u64::from(Strip::MAX_THICKNESS);
        assert!(strip(deepest).is_ok());
        for deeper in [deepest + 1, u64::MAX] {
            assert_eq!(strip(deeper), Err(WindowError::ThicknessOutOfRange(deeper)));
        }
    }

    #[test]
    fn its_depth_is_in_the_monitors_pixels() {
        let left = strip(40).unwrap();
        let scaled = Monitor {
            dpi: 144,
            ..monitor()
        };
        assert_eq!((left.edge(), left.depth(&monitor())), (Edge::Left, 40));
        assert_eq!(left.depth(&scaled), 60);
    }
}
