/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Colour glyphs that are made of layers (`COLR` version 0 with `CPAL`, the form of the flat
//! colour glyphs of Segoe UI Emoji): which layers a glyph has, and how they are laid on each
//! other. The DirectWrite rasteriser draws the outline of each layer. Nothing here asks the
//! system for anything, so the tests run on Linux too, where Skrifa is a dependency already.

use api::{ColorU, FontInstanceFlags, FontRenderMode};
use crate::gamma_lut::ColorLut;
use skrifa::raw::tables::colr::Colr;
use skrifa::raw::tables::cpal::Cpal;
use skrifa::raw::tables::glyf::{Glyf, Glyph};
use skrifa::raw::tables::head::Head;
use skrifa::raw::tables::loca::{Loca, LocaGlyph};
use skrifa::raw::types::GlyphId;
use skrifa::raw::{FontData, FontRead};
use std::convert::TryFrom;

/// The palette index that stands for the colour of the text.
const TEXT_COLOR: u16 = 0xFFFF;

// The font can be a website's: what one glyph may ask for is bounded. A glyph above one of
// these limits is drawn as its outline.
/// Layers of one glyph.
const MAX_LAYERS: usize = 1024;
/// Width and height of the box around all layers, in pixels.
const MAX_SIDE: i64 = 1024;
/// The pixels of all layers' boxes together.
const MAX_LAYER_PIXELS: i64 = 16 * MAX_SIDE * MAX_SIDE;
/// The points of all layers' outlines together: as many as one TrueType outline can have.
const MAX_POINTS: usize = 65_536;
/// Components within components.
const MAX_NESTING: usize = 16;

/// Whether the layers of a glyph are drawn in colour. It takes `EMBEDDED_BITMAPS`: only then
/// does the instance keep the real colour of the text (`prepared_color`). A glyph that is
/// rasterized already rotated or skewed cannot be a colour glyph: the shader of colour glyphs
/// would transform it a second time.
pub fn draws_color_layers(render_mode: FontRenderMode, flags: FontInstanceFlags) -> bool {
    render_mode != FontRenderMode::Mono &&
        flags.contains(FontInstanceFlags::EMBEDDED_BITMAPS) &&
        !flags.contains(FontInstanceFlags::TRANSFORM_GLYPHS)
}

/// The colour in which ordinary glyphs are preblended: grey of the same luminance for grey
/// text, and only the bits that the gamma tables tell apart.
pub fn preblend_color(render_mode: FontRenderMode, color: ColorU) -> ColorU {
    match render_mode {
        FontRenderMode::Mono => color,
        FontRenderMode::Alpha => color.luminance_color().quantize(),
        FontRenderMode::Subpixel => color.quantize(),
    }
}

/// The colour that a font instance keeps, and with it the key of its cached glyphs. A font with
/// `EMBEDDED_BITMAPS` may have layers in the colour of the text, which the shader does not tint:
/// it keeps the real colour, and its other glyphs take `preblend_color` when they are drawn.
pub fn prepared_color(
    render_mode: FontRenderMode,
    flags: FontInstanceFlags,
    color: ColorU,
) -> ColorU {
    if render_mode == FontRenderMode::Mono {
        // In mono mode the color of the font is irrelevant.
        ColorU::new(255, 255, 255, 255)
    } else if flags.contains(FontInstanceFlags::EMBEDDED_BITMAPS) {
        ColorU::new(color.r, color.g, color.b, 255)
    } else {
        preblend_color(render_mode, color)
    }
}

/// One layer: a glyph with an outline, filled with one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorLayer {
    pub glyph: u16,
    /// Red, green, blue and alpha, not premultiplied.
    pub color: [u8; 4],
}

/// What one layer covers: one byte of coverage for each pixel of its box. `left` and `top` are
/// in pixels, with the y axis downwards.
pub struct Coverage {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub alpha: Vec<u8>,
}

/// The layers of `glyph`, the lowest first, with the colours of the first palette. `None` if the
/// glyph has no layers, too many of them, or the tables cannot be read: it is then drawn as an
/// outline.
pub fn color_layers(
    colr: &[u8],
    cpal: &[u8],
    glyph: u16,
    text_color: [u8; 4],
) -> Option<Vec<ColorLayer>> {
    let colr = Colr::read(FontData::new(colr)).ok()?;
    let cpal = Cpal::read(FontData::new(cpal)).ok()?;
    let range = colr.v0_base_glyph(GlyphId::new(u32::from(glyph)))?;
    if range.len() > MAX_LAYERS {
        return None;
    }
    let first_color = usize::from(cpal.color_record_indices().first()?.get());
    let records = cpal.color_records_array()?.ok()?;
    let layers = range
        .map(|index| {
            let (layer_glyph, palette_index) = colr.v0_layer(index)?;
            let color = if palette_index == TEXT_COLOR {
                text_color
            } else if palette_index < cpal.num_palette_entries() {
                let record = records.get(first_color + usize::from(palette_index))?;
                [record.red(), record.green(), record.blue(), record.alpha()]
            } else {
                return None;
            };
            Some(ColorLayer {
                glyph: layer_glyph.to_u16(),
                color,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    if layers.is_empty() {
        return None;
    }
    Some(layers)
}

/// Whether the outlines of the layers, counted as often as they are drawn, are within
/// `MAX_POINTS`: DirectWrite's work for one layer grows with its points, and a glyph may name
/// one large outline in every layer. `head`, `loca` and `glyf` are the font's tables. `false`
/// too if an outline cannot be read.
pub fn outlines_within_limit(head: &[u8], loca: &[u8], glyf: &[u8], layers: &[ColorLayer]) -> bool {
    let count = || {
        let head = Head::read(FontData::new(head)).ok()?;
        let loca = Loca::read(FontData::new(loca), head.index_to_loc_format() == 1).ok()?;
        let glyf = Glyf::read(FontData::new(glyf)).ok()?;
        let mut left = MAX_POINTS;
        for layer in layers {
            let glyph = GlyphId::new(u32::from(layer.glyph));
            charge(&loca, &glyf, glyph, MAX_NESTING, &mut left)?;
        }
        Some(())
    };
    count().is_some()
}

/// Takes from `left` one for the glyph, its points, and the same for each of its components, so
/// that the work of counting is within the limit too. `None` when nothing is left.
fn charge(
    loca: &Loca,
    glyf: &Glyf,
    glyph: GlyphId,
    nesting: usize,
    left: &mut usize,
) -> Option<()> {
    *left = left.checked_sub(1)?;
    match loca.get(glyph, glyf)? {
        LocaGlyph::Empty => {}
        LocaGlyph::Glyph(Glyph::Simple(simple)) => {
            let contours = simple.end_pts_of_contours();
            let points = contours.last().map_or(0, |last| usize::from(last.get()) + 1);
            *left = left.checked_sub(points.max(contours.len()))?;
        }
        LocaGlyph::Glyph(Glyph::Composite(composite)) => {
            let nesting = nesting.checked_sub(1)?;
            for component in composite.components() {
                charge(loca, glyf, component.glyph.into(), nesting, left)?;
            }
        }
    }
    Some(())
}

fn scale(value: u8, by: u8) -> u8 {
    ((u32::from(value) * u32::from(by) + 127) / 255) as u8
}

/// The box of one layer as DirectWrite gives it, with the y axis downwards.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The box around all layers of a glyph.
pub enum Extent {
    /// No layer covers anything.
    Empty,
    /// Above a limit: nothing may be allocated for it.
    TooLarge,
    Canvas(Canvas),
}

/// Finds the box around the layers and checks the limits, before anything is allocated for a
/// layer or for the picture.
pub fn extent(layers: &[Bounds]) -> Extent {
    let (mut left, mut top) = (i64::MAX, i64::MAX);
    let (mut right, mut bottom) = (i64::MIN, i64::MIN);
    let mut pixels = 0;
    for layer in layers {
        let width = i64::from(layer.right) - i64::from(layer.left);
        let height = i64::from(layer.bottom) - i64::from(layer.top);
        if width <= 0 || height <= 0 {
            continue;
        }
        left = left.min(i64::from(layer.left));
        top = top.min(i64::from(layer.top));
        right = right.max(i64::from(layer.right));
        bottom = bottom.max(i64::from(layer.bottom));
        // The sides are checked first, so that the product and the sum cannot overflow.
        if right - left > MAX_SIDE || bottom - top > MAX_SIDE {
            return Extent::TooLarge;
        }
        pixels += width * height;
        if pixels > MAX_LAYER_PIXELS {
            return Extent::TooLarge;
        }
    }
    if pixels == 0 {
        return Extent::Empty;
    }
    Extent::Canvas(Canvas {
        left: left as i32,
        top: top as i32,
        width: (right - left) as usize,
        height: (bottom - top) as usize,
    })
}

/// The size and place of the picture of a glyph, within the limits.
pub struct Canvas {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
}

impl Canvas {
    /// The empty picture, premultiplied BGRA, with `padding` pixels on each side that `width`
    /// and `height` do not count.
    pub fn pixels(&self, padding: usize) -> Vec<u8> {
        vec![0u8; (self.width + padding * 2) * (self.height + padding * 2) * 4]
    }

    /// Lays one layer on what `pixels` holds. `None` if the layer is not inside the canvas, or
    /// its coverage is not one byte for each pixel of its box.
    pub fn lay(
        &self,
        pixels: &mut [u8],
        padding: usize,
        layer: &Coverage,
        [red, green, blue, alpha]: [u8; 4],
    ) -> Option<()> {
        if layer.width.checked_mul(layer.height) != Some(layer.alpha.len()) {
            return None;
        }
        if layer.width == 0 || layer.height == 0 {
            return Some(());
        }
        let x = usize::try_from(i64::from(layer.left) - i64::from(self.left)).ok()?;
        let y = usize::try_from(i64::from(layer.top) - i64::from(self.top)).ok()?;
        if x + layer.width > self.width || y + layer.height > self.height {
            return None;
        }
        let stride = self.width + padding * 2;
        for (row, coverage) in layer.alpha.chunks_exact(layer.width).enumerate() {
            for (column, &covered) in coverage.iter().enumerate() {
                let source_alpha = scale(covered, alpha);
                let source = [
                    scale(blue, source_alpha),
                    scale(green, source_alpha),
                    scale(red, source_alpha),
                    source_alpha,
                ];
                let at = ((y + padding + row) * stride + x + padding + column) * 4;
                for (below, above) in pixels[at..at + 4].iter_mut().zip(source.iter()) {
                    *below = above.saturating_add(scale(*below, 255 - source_alpha));
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// `COLR` version 0: glyph 5 has the layers 10, 11 and 12, glyph 6 a layer with a palette
    /// entry that there is none of.
    fn colr() -> Vec<u8> {
        let mut table = words(&[0, 2, 0, 14, 0, 26, 4]);
        table.extend(words(&[5, 0, 3, 6, 3, 1]));
        table.extend(words(&[10, 1, 11, 0, 12, TEXT_COLOR, 13, 2]));
        table
    }

    /// Two palettes of two entries. The first one starts at record 1.
    fn cpal() -> Vec<u8> {
        let mut table = words(&[0, 2, 2, 5, 0, 16, 1, 3]);
        // Blue, green, red, alpha.
        table.extend_from_slice(&[9, 9, 9, 9]);
        table.extend_from_slice(&[30, 20, 10, 255]);
        table.extend_from_slice(&[60, 50, 40, 128]);
        table.extend_from_slice(&[7, 7, 7, 7]);
        table.extend_from_slice(&[8, 8, 8, 8]);
        table
    }

    #[test]
    fn layers_take_the_colors_of_the_first_palette_and_of_the_text() {
        let layers = color_layers(&colr(), &cpal(), 5, [1, 2, 3, 4]).unwrap();
        assert_eq!(
            layers,
            vec![
                ColorLayer { glyph: 10, color: [40, 50, 60, 128] },
                ColorLayer { glyph: 11, color: [10, 20, 30, 255] },
                ColorLayer { glyph: 12, color: [1, 2, 3, 4] },
            ]
        );
    }

    #[test]
    fn a_glyph_without_usable_layers_is_left_to_its_outline() {
        assert_eq!(color_layers(&colr(), &cpal(), 4, [0; 4]), None);
        assert_eq!(color_layers(&colr(), &cpal(), 6, [0; 4]), None);
        assert_eq!(color_layers(&[], &cpal(), 5, [0; 4]), None);
        assert_eq!(color_layers(&colr(), &[], 5, [0; 4]), None);
    }

    fn coverage(left: i32, top: i32, alpha: &[u8]) -> Coverage {
        Coverage {
            left,
            top,
            width: alpha.len(),
            height: if alpha.is_empty() { 0 } else { 1 },
            alpha: alpha.to_vec(),
        }
    }

    fn bounds_of(layer: &Coverage) -> Bounds {
        Bounds {
            left: layer.left,
            top: layer.top,
            right: layer.left + layer.width as i32,
            bottom: layer.top + layer.height as i32,
        }
    }

    fn picture(layers: &[(Coverage, [u8; 4])], padding: usize) -> (Canvas, Vec<u8>) {
        let bounds: Vec<_> = layers.iter().map(|(layer, _)| bounds_of(layer)).collect();
        let canvas = match extent(&bounds) {
            Extent::Canvas(canvas) => canvas,
            _ => panic!("no canvas"),
        };
        let mut pixels = canvas.pixels(padding);
        for (layer, color) in layers {
            canvas.lay(&mut pixels, padding, layer, *color).unwrap();
        }
        (canvas, pixels)
    }

    #[test]
    fn a_later_layer_lies_on_an_earlier_one() {
        let layers = [
            (coverage(-1, 3, &[255, 255]), [200, 100, 0, 255]),
            (coverage(0, 3, &[128, 255]), [0, 0, 255, 255]),
            (coverage(50, 50, &[]), [255, 255, 255, 255]),
        ];
        let (canvas, pixels) = picture(&layers, 0);
        assert_eq!((canvas.left, canvas.top, canvas.width, canvas.height), (-1, 3, 3, 1));
        assert_eq!(
            pixels,
            [
                // The first layer alone, as BGRA.
                [0, 100, 200, 255],
                // Half of the second over the first.
                [128, 50, 100, 255],
                // The second alone.
                [255, 0, 0, 255],
            ]
            .concat()
        );
    }

    #[test]
    fn the_alpha_of_a_color_is_premultiplied_and_padding_stays_empty() {
        let layers = [(coverage(2, -4, &[255]), [255, 0, 100, 51])];
        let (canvas, pixels) = picture(&layers, 1);
        assert_eq!((canvas.left, canvas.top, canvas.width, canvas.height), (2, -4, 1, 1));
        let mut expected = vec![0; 3 * 3 * 4];
        expected[16..20].copy_from_slice(&[20, 0, 51, 51]);
        assert_eq!(pixels, expected);
    }

    #[test]
    fn a_layer_outside_the_canvas_is_refused() {
        let (canvas, mut pixels) = picture(&[(coverage(0, 0, &[1, 1]), [0; 4])], 1);
        for outside in [coverage(-1, 0, &[1]), coverage(1, 0, &[1, 1]), coverage(0, 1, &[1])] {
            assert!(canvas.lay(&mut pixels, 1, &outside, [0; 4]).is_none());
        }
    }

    #[test]
    fn a_coverage_of_the_wrong_length_is_refused() {
        let (canvas, mut pixels) = picture(&[(coverage(0, 0, &[1, 1]), [0; 4])], 0);
        for &length in &[1, 3] {
            let mut layer = coverage(0, 0, &[1, 1]);
            layer.alpha = vec![1; length];
            assert!(canvas.lay(&mut pixels, 0, &layer, [0; 4]).is_none());
        }
    }

    #[test]
    fn layers_are_drawn_only_where_the_text_keeps_its_color() {
        let bitmaps = FontInstanceFlags::EMBEDDED_BITMAPS;
        let transform = FontInstanceFlags::TRANSFORM_GLYPHS;
        for &mode in &[FontRenderMode::Alpha, FontRenderMode::Subpixel] {
            assert!(draws_color_layers(mode, bitmaps));
            assert!(!draws_color_layers(mode, FontInstanceFlags::empty()));
            assert!(!draws_color_layers(mode, transform));
            assert!(!draws_color_layers(mode, bitmaps | transform));
        }
        assert!(!draws_color_layers(FontRenderMode::Mono, bitmaps));
    }

    fn boxed(left: i32, top: i32, right: i32, bottom: i32) -> Bounds {
        Bounds { left, top, right, bottom }
    }

    fn too_large(layers: &[Bounds]) -> bool {
        matches!(extent(layers), Extent::TooLarge)
    }

    #[test]
    fn layers_that_cover_nothing_make_no_picture() {
        assert!(matches!(extent(&[]), Extent::Empty));
        let nothing = [boxed(0, 0, 0, 5), boxed(0, 0, 5, 0), boxed(5, 5, -5000, -5000)];
        assert!(matches!(extent(&nothing), Extent::Empty));
    }

    #[test]
    fn each_side_of_the_common_box_is_bounded() {
        let side = MAX_SIDE as i32;
        assert!(!too_large(&[boxed(0, 0, side, 1)]));
        assert!(too_large(&[boxed(0, 0, side + 1, 1)]));
        assert!(!too_large(&[boxed(0, 0, 1, side)]));
        assert!(too_large(&[boxed(0, 0, 1, side + 1)]));
        // Two small layers far apart.
        assert!(too_large(&[boxed(0, 0, 1, 1), boxed(side, 0, side + 1, 1)]));
        assert!(too_large(&[boxed(0, 0, 1, 1), boxed(0, side, 1, side + 1)]));
        let all = boxed(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert!(too_large(&[all]));
    }

    #[test]
    fn the_pixels_of_all_layers_together_are_bounded() {
        let side = MAX_SIDE as i32;
        let full = (MAX_LAYER_PIXELS / (MAX_SIDE * MAX_SIDE)) as usize;
        let mut layers = vec![boxed(0, 0, side, side); full];
        assert!(!too_large(&layers));
        layers.push(boxed(0, 0, 1, 1));
        assert!(too_large(&layers));
    }

    #[test]
    fn the_layers_of_a_glyph_are_bounded() {
        // Glyph 5 with `count` layers, all of glyph 10 and palette entry 0.
        let colr = |count: usize| {
            let mut table = words(&[0, 1, 0, 14, 0, 20, count as u16]);
            table.extend(words(&[5, 0, count as u16]));
            for _ in 0..count {
                table.extend(words(&[10, 0]));
            }
            table
        };
        let layers = color_layers(&colr(MAX_LAYERS), &cpal(), 5, [0; 4]);
        assert_eq!(layers.map(|layers| layers.len()), Some(MAX_LAYERS));
        assert_eq!(color_layers(&colr(MAX_LAYERS + 1), &cpal(), 5, [0; 4]), None);
    }

    /// `head`, `loca` and `glyf` of these glyphs.
    fn truetype(glyphs: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut head = vec![0; 54];
        head[1] = 1;
        // `indexToLocFormat`: offsets of four bytes.
        head[51] = 1;
        let (mut loca, mut glyf) = (vec![0; 4], Vec::new());
        for glyph in glyphs {
            glyf.extend_from_slice(glyph);
            loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        }
        (head, loca, glyf)
    }

    /// A glyph of one contour of `points` points. The points themselves are not read.
    fn simple(points: u16) -> Vec<u8> {
        words(&[1, 0, 0, 0, 0, points - 1, 0])
    }

    /// A glyph made of these glyphs.
    fn composite(children: &[u16]) -> Vec<u8> {
        let mut glyph = words(&[0xFFFF, 0, 0, 0, 0]);
        for (at, &child) in children.iter().enumerate() {
            // Offsets in bytes; 0x20: more components follow.
            let flags = if at + 1 < children.len() { 0x22 } else { 0x02 };
            glyph.extend(words(&[flags, child, 0]));
        }
        glyph
    }

    fn within(glyphs: &[Vec<u8>], layers: &[u16]) -> bool {
        let (head, loca, glyf) = truetype(glyphs);
        let layers: Vec<_> = layers
            .iter()
            .map(|&glyph| ColorLayer { glyph, color: [0; 4] })
            .collect();
        outlines_within_limit(&head, &loca, &glyf, &layers)
    }

    #[test]
    fn the_points_of_all_layers_together_are_bounded() {
        // Each layer is charged one, and its points.
        let quarter = (MAX_POINTS / 4 - 1) as u16;
        let glyphs = [simple(quarter), simple(quarter + 1), Vec::new()];
        assert!(within(&glyphs, &[0, 0, 0, 0]));
        assert!(!within(&glyphs, &[0, 0, 0, 1]));
        assert!(!within(&glyphs, &[0, 0, 0, 0, 2]));
    }

    #[test]
    fn the_points_of_components_are_counted() {
        let part = (MAX_POINTS / 4) as u16;
        let glyphs = [simple(part), composite(&[0, 0, 0]), composite(&[0, 0, 0, 0])];
        assert!(within(&glyphs, &[1]));
        assert!(!within(&glyphs, &[2]));
        assert!(!within(&glyphs, &[1, 1]));
    }

    #[test]
    fn counting_ends_for_components_without_end() {
        // A glyph made of itself, and one that doubles at each level without any point.
        assert!(!within(&[composite(&[0])], &[0]));
        let mut glyphs = vec![Vec::new()];
        for level in 0..MAX_NESTING as u16 {
            glyphs.push(composite(&[level, level]));
        }
        assert!(within(&glyphs, &[10]));
        assert!(!within(&glyphs, &[MAX_NESTING as u16]));
    }

    #[test]
    fn an_outline_that_cannot_be_read_is_not_within_the_limit() {
        assert!(within(&[simple(4)], &[0]));
        assert!(!within(&[simple(4)], &[1]));
        assert!(!within(&[vec![0, 1]], &[0]));
    }

    #[test]
    fn a_layer_in_the_text_color_keeps_a_red_text_red() {
        let red = ColorU::new(255, 0, 0, 128);
        for mode in [FontRenderMode::Alpha, FontRenderMode::Subpixel] {
            let kept = prepared_color(mode, FontInstanceFlags::EMBEDDED_BITMAPS, red);
            assert_eq!(kept, ColorU::new(255, 0, 0, 255));
            let layers = color_layers(&colr(), &cpal(), 5, [kept.r, kept.g, kept.b, 255]);
            assert_eq!(layers.unwrap()[2].color, [255, 0, 0, 255]);
            // Ordinary glyphs are preblended as in a font without the flag.
            let ordinary = prepared_color(mode, FontInstanceFlags::empty(), red);
            assert_eq!(preblend_color(mode, kept), ordinary);
        }
        assert_eq!(
            prepared_color(FontRenderMode::Alpha, FontInstanceFlags::empty(), red),
            ColorU::new(36, 36, 36, 255),
        );
        assert_eq!(
            prepared_color(FontRenderMode::Mono, FontInstanceFlags::EMBEDDED_BITMAPS, red),
            ColorU::new(255, 255, 255, 255),
        );
    }
}
