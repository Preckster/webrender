/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Finite scales and whole numbers for sizes and positions that were calculated with transforms.

use api::units::{DevicePixel, LayoutPixel, LayoutSize};
use euclid::{Box2D, Point2D, Scale, Size2D, Transform3D, Vector2D};

/// As in `MaxRect`: the difference of two such coordinates still fits into an `i32`.
const MAX_COORD: f32 = 1.0e9;

fn whole(value: f32) -> i32 {
    // `clamp` keeps what is not a number, and `as` makes 0 of it.
    value.clamp(-MAX_COORD, MAX_COORD) as i32
}

/// Like `to_i32`, for values of any size: what is too large becomes the largest coordinate, and
/// what is not a number becomes 0, so that a size without a meaning is empty.
pub trait ToDrawableI32 {
    type Whole;
    fn to_drawable_i32(&self) -> Self::Whole;
}

impl<U> ToDrawableI32 for Point2D<f32, U> {
    type Whole = Point2D<i32, U>;
    fn to_drawable_i32(&self) -> Self::Whole {
        Point2D::new(whole(self.x), whole(self.y))
    }
}

impl<U> ToDrawableI32 for Vector2D<f32, U> {
    type Whole = Vector2D<i32, U>;
    fn to_drawable_i32(&self) -> Self::Whole {
        Vector2D::new(whole(self.x), whole(self.y))
    }
}

impl<U> ToDrawableI32 for Size2D<f32, U> {
    type Whole = Size2D<i32, U>;
    fn to_drawable_i32(&self) -> Self::Whole {
        Size2D::new(whole(self.width), whole(self.height))
    }
}

impl<U> ToDrawableI32 for Box2D<f32, U> {
    type Whole = Box2D<i32, U>;
    fn to_drawable_i32(&self) -> Self::Whole {
        Box2D::new(self.min.to_drawable_i32(), self.max.to_drawable_i32())
    }
}

/// The scale, or, if the size is not finite at that scale, the one at which its longer side has the
/// largest length that is drawn.
pub fn finite_scale(
    size: LayoutSize,
    scale: Scale<f32, LayoutPixel, DevicePixel>,
    max_length: f32,
) -> Scale<f32, LayoutPixel, DevicePixel> {
    let scaled = size * scale;
    if scaled.width.is_finite() && scaled.height.is_finite() {
        scale
    } else {
        Scale::new(max_length / size.width.max(size.height))
    }
}

pub fn is_finite_transform<Src, Dst>(transform: &Transform3D<f32, Src, Dst>) -> bool {
    transform.to_array().iter().all(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_task_cache::to_cache_size;
    use api::units::DeviceIntSize;

    type Rect = Box2D<f32, DevicePixel>;

    #[test]
    fn ordinary_values_are_as_with_to_i32() {
        for value in [0.0, 0.4, 0.5, 0.9, 1.0, 1.5, 4096.0, 16777216.0, 1.0e9] {
            for value in [value, -value] {
                let size = Size2D::<f32, DevicePixel>::new(value, 1.0);
                assert_eq!(size.to_drawable_i32(), size.to_i32());
                let rect = Rect::new(Point2D::new(value, -3.5), Point2D::new(value, 7.5));
                assert_eq!(rect.to_drawable_i32(), rect.to_i32());
            }
        }
    }

    #[test]
    fn values_of_any_size_become_whole_numbers() {
        let everything = Rect::new(
            Point2D::new(f32::NEG_INFINITY, -1.0e38),
            Point2D::new(f32::INFINITY, 1.0e38),
        );
        let size = everything.to_drawable_i32().size();
        assert_eq!(size, DeviceIntSize::new(2_000_000_000, 2_000_000_000));
        let nothing = Size2D::<f32, DevicePixel>::new(f32::NAN, 5.0);
        assert_eq!(nothing.to_drawable_i32(), DeviceIntSize::new(0, 5));
    }

    #[test]
    fn a_scale_is_kept_while_the_size_is_finite() {
        let size = LayoutSize::new(200.0, 2.0);
        for scale in [0.0, 0.5, 1.0, 1.0e10, 1.0e36] {
            assert_eq!(finite_scale(size, Scale::new(scale), 4096.0).0, scale);
        }
        assert_eq!(finite_scale(size, Scale::new(1.0e38), 4096.0).0, 20.48);
        assert_eq!(finite_scale(size, Scale::new(f32::INFINITY), 4096.0).0, 20.48);
    }

    #[test]
    fn a_task_of_the_cache_keeps_its_shape_at_any_scale() {
        let size = LayoutSize::new(200.0, 100.0);
        for scale in [100.0, 1.0e10, 1.0e38, f32::INFINITY] {
            let mut used = Scale::new(scale);
            assert_eq!(to_cache_size(size, &mut used), DeviceIntSize::new(4096, 2048), "{scale}");
            assert!((used.0 - 20.48).abs() < 0.001, "{scale}: {}", used.0);
        }
        let mut used = Scale::new(2.0);
        assert_eq!(to_cache_size(size, &mut used), DeviceIntSize::new(400, 200));
        assert_eq!(used.0, 2.0);
    }
}
