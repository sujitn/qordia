//! Where windows are and how large.

use qordia_types::windows_v1 as wire;

use crate::{Kind, WindowError};

/// Where the top left corner of a window is on the desktop, in logical pixels from the top left
/// of the primary monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    /// Pixels from the left. Negative on monitors to the left.
    pub x: i32,
    /// Pixels from the top. Negative on monitors above.
    pub y: i32,
}

impl TryFrom<wire::Position> for Position {
    type Error = WindowError;

    fn try_from(wire::Position { x, y }: wire::Position) -> Result<Self, WindowError> {
        match (i32::try_from(x), i32::try_from(y)) {
            (Ok(x), Ok(y)) => Ok(Self { x, y }),
            _ => Err(WindowError::PositionOutOfRange { x, y }),
        }
    }
}

impl From<Position> for wire::Position {
    fn from(position: Position) -> Self {
        Self {
            x: position.x.into(),
            y: position.y.into(),
        }
    }
}

/// Where the top left corner of a window is on the desktop, in physical pixels, so it is exact on
/// monitors that scale differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Corner {
    /// Pixels from the left.
    pub x: i32,
    /// Pixels from the top.
    pub y: i32,
    /// The pixels per inch of the window, as the system scales it: 96 for no scaling.
    pub dpi: u32,
}

impl Corner {
    /// Where it is for apps.
    #[must_use]
    pub fn position(self) -> Position {
        let axis = |pixels: i32| physical(logical(pixels.into(), self.dpi), DPI);
        Position {
            x: axis(self.x),
            y: axis(self.y),
        }
    }
}

/// The pixels per inch where a logical pixel is a physical one.
const DPI: u32 = 96;

/// `pixels` physical ones as logical ones.
pub(crate) fn logical(pixels: i64, dpi: u32) -> i64 {
    scaled(pixels, DPI, dpi)
}

/// `pixels` logical ones as physical ones, or as many as there can be.
pub(crate) fn physical(pixels: i64, dpi: u32) -> i32 {
    let pixels = scaled(pixels, dpi, DPI);
    i32::try_from(pixels).unwrap_or(if pixels < 0 { i32::MIN } else { i32::MAX })
}

/// `pixels * by / over`, rounded.
fn scaled(pixels: i64, by: u32, over: u32) -> i64 {
    let over = i64::from(over.max(1));
    pixels
        .saturating_mul(by.into())
        .saturating_add(over / 2)
        .div_euclid(over)
}

/// A window size in logical pixels, between [`Size::min`] of its window's kind and [`Size::MAX`]
/// on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// The smallest window an app can ask for.
    pub const MIN: Self = Self {
        width: 200,
        height: 150,
    };
    /// The smallest window a module can ask for, which a bar or a one-line toast fits.
    pub const MODULE_MIN: Self = Self {
        width: 32,
        height: 32,
    };
    /// The largest window an app can ask for.
    pub const MAX: Self = Self {
        width: 16_384,
        height: 16_384,
    };
    /// The size of an app window when the manifest does not give one.
    pub const DEFAULT: Self = Self {
        width: 1024,
        height: 768,
    };

    /// The smallest window of `kind`.
    #[must_use]
    pub const fn min(kind: Kind) -> Self {
        match kind {
            Kind::App => Self::MIN,
            Kind::Module => Self::MODULE_MIN,
        }
    }

    /// A size for an app's window, within [`Size::MIN`] and [`Size::MAX`].
    ///
    /// # Errors
    ///
    /// As [`Size::of`].
    pub fn new(width: i64, height: i64) -> Result<Self, WindowError> {
        Self::of(Kind::App, width, height)
    }

    /// A size for a window of `kind`, within [`Size::min`] and [`Size::MAX`]. Takes the
    /// manifest's integers, so an error reports the values as written.
    ///
    /// # Errors
    ///
    /// [`WindowError::SizeOutOfRange`] when either axis is outside its range.
    pub fn of(kind: Kind, width: i64, height: i64) -> Result<Self, WindowError> {
        let min = Self::min(kind);
        let axis = |value: i64, min: u32, max: u32| {
            u32::try_from(value)
                .ok()
                .filter(|v| (min..=max).contains(v))
        };
        let w = axis(width, min.width, Self::MAX.width);
        let h = axis(height, min.height, Self::MAX.height);
        let (Some(width), Some(height)) = (w, h) else {
            return Err(WindowError::SizeOutOfRange { width, height, min });
        };
        Ok(Self { width, height })
    }

    /// The size nearest to one the window system reports for a window of `kind`, which may
    /// round, or let a user go past the bounds for what the window can ask for.
    #[must_use]
    pub fn nearest(kind: Kind, width: u32, height: u32) -> Self {
        let min = Self::min(kind);
        Self {
            width: width.clamp(min.width, Self::MAX.width),
            height: height.clamp(min.height, Self::MAX.height),
        }
    }

    /// Width in logical pixels.
    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Height in logical pixels.
    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }
}

impl TryFrom<wire::Size> for Size {
    type Error = WindowError;

    fn try_from(size: wire::Size) -> Result<Self, WindowError> {
        Self::new(size.width, size.height)
    }
}

impl From<Size> for wire::Size {
    fn from(size: Size) -> Self {
        Self {
            width: size.width.into(),
            height: size.height.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn bounds_are_inclusive() {
        for size in [Size::MIN, Size::MAX, Size::DEFAULT] {
            let (width, height) = (i64::from(size.width()), i64::from(size.height()));
            assert_eq!(Size::new(width, height), Ok(size));
        }
        let below = Size::new(199, 150).unwrap_err();
        let min = Size::MIN;
        assert_eq!(
            below,
            WindowError::SizeOutOfRange {
                width: 199,
                height: 150,
                min
            }
        );
        assert_eq!(
            below.to_string(),
            "window size 199x150 is outside 200x150 to 16384x16384"
        );
        let error = Size::new(-5, i64::MAX).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "window size -5x{} is outside 200x150 to 16384x16384",
                i64::MAX
            )
        );
        assert!(Size::new(200, 16_385).is_err());
    }

    #[test]
    fn a_module_window_may_be_as_small_as_a_bar() {
        let bar = Size::of(Kind::Module, 1280, 32).unwrap();
        assert_eq!((bar.width(), bar.height()), (1280, 32));
        assert!(Size::new(1280, 32).is_err());
        let error = Size::of(Kind::Module, 31, 32).unwrap_err();
        assert_eq!(
            error.to_string(),
            "window size 31x32 is outside 32x32 to 16384x16384"
        );
    }

    #[test]
    fn positions_outside_every_desktop_are_refused() {
        let at = |x, y| Position::try_from(wire::Position { x, y });
        let left = Position { x: -1920, y: 40 };
        assert_eq!(at(-1920, 40), Ok(left));
        assert_eq!(
            wire::Position::from(left),
            wire::Position { x: -1920, y: 40 }
        );
        let edge = i64::from(i32::MAX);
        assert!(at(edge, 0).is_ok());
        let error = at(0, edge + 1).unwrap_err();
        assert_eq!(error, WindowError::PositionOutOfRange { x: 0, y: edge + 1 });
        assert_eq!(
            error.to_string(),
            "window position 0,2147483648 is too far from the desktop"
        );
    }

    proptest! {
        #[test]
        fn reported_sizes_come_within_bounds(width in any::<u32>(), height in any::<u32>()) {
            for kind in [Kind::App, Kind::Module] {
                let size = Size::nearest(kind, width, height);
                let wire::Size { width: w, height: h } = size.into();
                prop_assert_eq!(Size::of(kind, w, h), Ok(size));
                if let Ok(exact) = Size::of(kind, width.into(), height.into()) {
                    prop_assert_eq!(size, exact);
                }
            }
        }

        #[test]
        fn accepted_sizes_are_within_bounds(width in any::<i64>(), height in any::<i64>()) {
            for kind in [Kind::App, Kind::Module] {
                let min = Size::min(kind);
                if let Ok(size) = Size::of(kind, width, height) {
                    prop_assert!((min.width()..=Size::MAX.width()).contains(&size.width()));
                    prop_assert!((min.height()..=Size::MAX.height()).contains(&size.height()));
                }
            }
        }
    }
}
