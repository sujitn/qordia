//! Window sizes. Positions and monitor clamping arrive with layouts in M5.

use crate::WindowError;

/// A window size in logical pixels, between [`Size::MIN`] and [`Size::MAX`] on each axis.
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

    /// A size within [`Size::MIN`] and [`Size::MAX`]. Takes the manifest's integers, so an
    /// error reports the values as written.
    ///
    /// # Errors
    ///
    /// [`WindowError::SizeOutOfRange`] when either axis is outside its range.
    pub fn new(width: i64, height: i64) -> Result<Self, WindowError> {
        let axis = |value: i64, min: u32, max: u32| {
            u32::try_from(value)
                .ok()
                .filter(|v| (min..=max).contains(v))
        };
        let w = axis(width, Self::MIN.width, Self::MAX.width);
        let h = axis(height, Self::MIN.height, Self::MAX.height);
        let (Some(width), Some(height)) = (w, h) else {
            return Err(WindowError::SizeOutOfRange { width, height });
        };
        Ok(Self { width, height })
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
        assert_eq!(
            below,
            WindowError::SizeOutOfRange {
                width: 199,
                height: 150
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

    proptest! {
        #[test]
        fn accepted_sizes_are_within_bounds(width in any::<i64>(), height in any::<i64>()) {
            if let Ok(size) = Size::new(width, height) {
                prop_assert!((Size::MIN.width()..=Size::MAX.width()).contains(&size.width()));
                prop_assert!((Size::MIN.height()..=Size::MAX.height()).contains(&size.height()));
            }
        }
    }
}
