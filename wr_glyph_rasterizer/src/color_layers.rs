/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Colour glyphs that are made of layers (`COLR` version 0 with `CPAL`, the form of the flat
//! colour glyphs of Segoe UI Emoji): which layers a glyph has, and how they are laid on each
//! other. The DirectWrite rasteriser draws the outline of each layer. Nothing here asks the
//! system for anything, so the tests run on every system.

use skrifa::raw::tables::colr::Colr;
use skrifa::raw::tables::cpal::Cpal;
use skrifa::raw::types::GlyphId;
use skrifa::raw::{FontData, FontRead};

/// The palette index that stands for the colour of the text.
const TEXT_COLOR: u16 = 0xFFFF;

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
/// glyph has no layers or the tables cannot be read: it is then drawn as an outline.
pub fn color_layers(
    colr: &[u8],
    cpal: &[u8],
    glyph: u16,
    text_color: [u8; 4],
) -> Option<Vec<ColorLayer>> {
    let colr = Colr::read(FontData::new(colr)).ok()?;
    let cpal = Cpal::read(FontData::new(cpal)).ok()?;
    let range = colr.v0_base_glyph(GlyphId::new(u32::from(glyph)))?;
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

fn scale(value: u8, by: u8) -> u8 {
    ((u32::from(value) * u32::from(by) + 127) / 255) as u8
}

/// Lays the layers on each other, the first at the bottom. Returns the box of all of them and
/// its pixels as premultiplied BGRA, with `padding` empty pixels on each side that the box does
/// not count. `None` if no layer covers anything.
pub fn composite(
    layers: &[(Coverage, [u8; 4])],
    padding: usize,
) -> Option<(i32, i32, usize, usize, Vec<u8>)> {
    let covering = || {
        layers
            .iter()
            .filter(|(layer, _)| layer.width > 0 && layer.height > 0)
    };
    let left = covering().map(|(layer, _)| layer.left).min()?;
    let top = covering().map(|(layer, _)| layer.top).min()?;
    let right = covering()
        .map(|(layer, _)| layer.left + layer.width as i32)
        .max()?;
    let bottom = covering()
        .map(|(layer, _)| layer.top + layer.height as i32)
        .max()?;
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    let stride = width + padding * 2;
    let mut pixels = vec![0u8; stride * (height + padding * 2) * 4];
    for (layer, [red, green, blue, alpha]) in covering() {
        let x0 = (layer.left - left) as usize + padding;
        let y0 = (layer.top - top) as usize + padding;
        for (row, coverage) in layer.alpha.chunks_exact(layer.width).enumerate() {
            for (column, &covered) in coverage.iter().enumerate() {
                let source_alpha = scale(covered, *alpha);
                let source = [
                    scale(*blue, source_alpha),
                    scale(*green, source_alpha),
                    scale(*red, source_alpha),
                    source_alpha,
                ];
                let at = ((y0 + row) * stride + x0 + column) * 4;
                for (below, above) in pixels[at..at + 4].iter_mut().zip(source.iter()) {
                    *below = above.saturating_add(scale(*below, 255 - source_alpha));
                }
            }
        }
    }
    Some((left, top, width, height, pixels))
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

    #[test]
    fn a_later_layer_lies_on_an_earlier_one() {
        let layers = [
            (coverage(-1, 3, &[255, 255]), [200, 100, 0, 255]),
            (coverage(0, 3, &[128, 255]), [0, 0, 255, 255]),
            (coverage(50, 50, &[]), [255, 255, 255, 255]),
        ];
        let (left, top, width, height, pixels) = composite(&layers, 0).unwrap();
        assert_eq!((left, top, width, height), (-1, 3, 3, 1));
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
        let (left, top, width, height, pixels) = composite(&layers, 1).unwrap();
        assert_eq!((left, top, width, height), (2, -4, 1, 1));
        let mut expected = vec![0; 3 * 3 * 4];
        expected[16..20].copy_from_slice(&[20, 0, 51, 51]);
        assert_eq!(pixels, expected);
    }

    #[test]
    fn layers_that_cover_nothing_make_no_picture() {
        assert!(composite(&[(coverage(0, 0, &[]), [0; 4])], 1).is_none());
    }
}
