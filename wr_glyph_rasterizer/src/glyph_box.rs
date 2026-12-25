/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The limit of the picture of one glyph. A font says how large its glyphs are, and the font can
//! be a website's: every rasteriser asks here before it takes memory for a picture.
//!
//! The largest font size that is rasterized is `FONT_SIZE_LIMIT` (320 px), however large the
//! text, the zoom or the scale of the screen: `MAX_SIDE` is 12.5 em of it, and `MAX_PIXELS` is
//! forty times its em square. With the four subpixel variants of a glyph side by side,
//! `MAX_SIDE` stays within a texture of 16,384 pixels.

/// Width and height of the box of a glyph, in pixels.
pub const MAX_SIDE: i64 = 4000;
/// The pixels of the box of a glyph.
pub const MAX_PIXELS: i64 = 4 * 1024 * 1024;

/// Width and height of the box from `left`, `top` to `right`, `bottom`, with the y axis
/// downwards. `None` if the box is above a limit or its edges are the wrong way round: the glyph
/// is then left out. An empty box is within the limits.
pub fn checked_size(left: i32, top: i32, right: i32, bottom: i32) -> Option<(i32, i32)> {
    let width = i64::from(right) - i64::from(left);
    let height = i64::from(bottom) - i64::from(top);
    if within_limits(width, height) {
        Some((width as i32, height as i32))
    } else {
        None
    }
}

/// Whether a picture of this size may be made.
pub fn within_limits(width: i64, height: i64) -> bool {
    // The sides are checked first, so that the product cannot overflow.
    (0 ..= MAX_SIDE).contains(&width) &&
        (0 ..= MAX_SIDE).contains(&height) &&
        width * height <= MAX_PIXELS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_side_has_a_limit() {
        assert_eq!(checked_size(0, 0, 4000, 1), Some((4000, 1)));
        assert_eq!(checked_size(0, 0, 4001, 1), None);
        assert_eq!(checked_size(0, 0, 1, 4000), Some((1, 4000)));
        assert_eq!(checked_size(0, 0, 1, 4001), None);
    }

    #[test]
    fn the_pixels_have_a_limit() {
        assert_eq!(checked_size(-1024, -1024, 1024, 1024), Some((2048, 2048)));
        assert_eq!(checked_size(-1024, -1024, 1025, 1024), None);
    }

    #[test]
    fn no_box_overflows() {
        let (min, max) = (i32::MIN, i32::MAX);
        assert_eq!(checked_size(min, min, max, max), None);
        assert_eq!(checked_size(max, max, min, min), None);
        assert_eq!(checked_size(1, 0, 0, 1), None);
        assert_eq!(checked_size(5, 5, 5, 5), Some((0, 0)));
        assert!(!within_limits(i64::MAX, i64::MAX));
    }
}
