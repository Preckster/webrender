/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The box of a glyph of a made font, at the largest size that is rasterized: within the limit of
//! `glyph_box` the glyph is drawn, above it the glyph is left out.

use std::sync::Arc;

use api::units::DevicePoint;
use api::{FontInstanceKey, FontKey, FontTemplate, IdNamespace};
use wr_glyph_rasterizer::profiler::GlyphRasterizeProfiler;
use wr_glyph_rasterizer::{
    BaseFontInstance, FontInstance, GlyphKey, GlyphRasterizer, SubpixelDirection,
};

/// Width and height of each glyph in font units, 20 px each at 320 px, and whether it is drawn.
const CASES: [(i16, i16, bool); 6] = [
    (16, 16, true),
    (175, 16, true),
    (250, 16, false),
    (120, 120, false),
    (2000, 2000, false),
    (32767, 32767, false),
];

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn be32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}

/// A TrueType font of 16 units per em whose glyph `i + 1`, the letter `a + i`, is a filled
/// rectangle of `CASES[i]`.
fn font() -> Vec<u8> {
    let count = CASES.len() as u16 + 1;
    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    be32(&mut loca, 0);
    be32(&mut loca, 0); // .notdef is empty
    for &(w, h, _) in CASES.iter() {
        be16(&mut glyf, 1); // one contour
        for x in [0, 0, w, h].iter() {
            be16(&mut glyf, *x as u16);
        }
        be16(&mut glyf, 3); // its last point
        be16(&mut glyf, 0); // no instructions
        glyf.extend_from_slice(&[1; 4]); // on the curve, two-byte steps
        for x in [0, 0, w, 0].iter() {
            be16(&mut glyf, *x as u16);
        }
        for y in [0, h, 0, -h].iter() {
            be16(&mut glyf, *y as u16);
        }
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        be32(&mut loca, glyf.len() as u32);
    }

    let mut head = Vec::new();
    for x in [0x0001_0000, 0x0001_0000, 0, 0x5F0F_3CF5].iter() {
        be32(&mut head, *x);
    }
    be16(&mut head, 3);
    be16(&mut head, 16); // unitsPerEm
    head.extend_from_slice(&[0; 16]); // dates
    for x in [0, 0, 32767u16, 32767, 0, 8, 2, 1, 0].iter() {
        be16(&mut head, *x);
    }

    let mut hhea = Vec::new();
    be32(&mut hhea, 0x0001_0000);
    for x in [16, 0, 0, 16u16, 0, 0, 16, 1, 0, 0, 0, 0, 0, 0, 0, count].iter() {
        be16(&mut hhea, *x);
    }
    let mut maxp = Vec::new();
    be32(&mut maxp, 0x0001_0000);
    for x in [count, 4, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0].iter() {
        be16(&mut maxp, *x);
    }
    let mut hmtx = Vec::new();
    for _ in 0..count {
        be16(&mut hmtx, 16);
        be16(&mut hmtx, 0);
    }

    // cmap, format 4.
    let mut cmap = Vec::new();
    for x in [0, 1, 3, 1u16].iter() {
        be16(&mut cmap, *x);
    }
    be32(&mut cmap, 12);
    let last = 0x61 + count - 2;
    for x in [4, 32, 0, 4, 4, 1, 0, last, 0xFFFF, 0, 0x61, 0xFFFF].iter() {
        be16(&mut cmap, *x);
    }
    for x in [1u16.wrapping_sub(0x61), 1, 0, 0].iter() {
        be16(&mut cmap, *x);
    }

    let mut name = Vec::new();
    for x in [0, 4, 6 + 12 * 4u16].iter() {
        be16(&mut name, *x);
    }
    let mut data: Vec<u8> = Vec::new();
    for (id, s) in [(1u16, "Boxes"), (2, "Regular"), (4, "Boxes Regular"), (6, "Boxes-Regular")].iter()
    {
        let utf16: Vec<u8> = s.encode_utf16().flat_map(|c| c.to_be_bytes().to_vec()).collect();
        for x in [3, 1, 0x409, *id, utf16.len() as u16, data.len() as u16].iter() {
            be16(&mut name, *x);
        }
        data.extend(utf16);
    }
    name.extend(data);

    let mut os2 = Vec::new();
    for x in [4, 16, 400, 5, 0u16].iter() {
        be16(&mut os2, *x);
    }
    os2.extend_from_slice(&[0; 22]); // subscripts to family class
    os2.extend_from_slice(&[0; 10]); // panose
    for x in [1, 0, 0, 0].iter() {
        be32(&mut os2, *x);
    }
    os2.extend_from_slice(b"NONE");
    for x in [0x40, 0x61, last, 16, 0, 0, 16, 0].iter() {
        be16(&mut os2, *x);
    }
    be32(&mut os2, 1);
    be32(&mut os2, 0);
    for x in [8, 12, 0, 32, 1u16].iter() {
        be16(&mut os2, *x);
    }

    let mut post = Vec::new();
    be32(&mut post, 0x0003_0000);
    post.extend_from_slice(&[0; 28]);

    let tables: [(&[u8; 4], Vec<u8>); 10] = [
        (b"OS/2", os2),
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
        (b"name", name),
        (b"post", post),
    ];
    let mut out = Vec::new();
    be32(&mut out, 0x0001_0000);
    for x in [10, 128, 3, 32u16].iter() {
        be16(&mut out, *x);
    }
    let mut offset = 12 + 16 * tables.len();
    for (tag, table) in tables.iter() {
        out.extend_from_slice(*tag);
        be32(&mut out, 0);
        be32(&mut out, offset as u32);
        be32(&mut out, table.len() as u32);
        offset += (table.len() + 3) & !3;
    }
    for (_, table) in tables.iter() {
        out.extend_from_slice(table);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

struct Profiler;

impl GlyphRasterizeProfiler for Profiler {
    fn start_time(&mut self) {}
    fn end_time(&mut self) -> f64 {
        0.
    }
    fn set(&mut self, _value: f64) {}
}

#[test]
fn a_glyph_above_the_limit_is_left_out() {
    let workers = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    let mut rasterizer = GlyphRasterizer::new(Arc::new(workers), None, true);
    let key = FontKey::new(IdNamespace(0), 1);
    rasterizer.add_font(key, FontTemplate::Raw(Arc::new(font()), 0));
    let instance = FontInstance::from_base(Arc::new(BaseFontInstance::new(
        FontInstanceKey::new(IdNamespace(0), 1),
        key,
        320.0,
        None,
        None,
        Vec::new(),
    )));

    for (case, &(width, height, is_drawn)) in CASES.iter().enumerate() {
        let index = rasterizer
            .get_glyph_index(key, (b'a' + case as u8) as char)
            .expect("a glyph");
        let dimensions = rasterizer.get_glyph_dimensions(&instance, index);
        assert_eq!(dimensions.is_some(), is_drawn, "{} by {}", width, height);
        let keys = [GlyphKey::new(
            index,
            DevicePoint::zero(),
            SubpixelDirection::None,
        )];
        rasterizer.request_glyphs(instance.clone(), &keys, |_| true);
        let mut drawn = Vec::new();
        rasterizer.resolve_glyphs(
            |job, _| drawn.push(job.result.map(|glyph| (glyph.width, glyph.height)).ok()),
            &mut Profiler,
        );
        match drawn[..] {
            [Some((w, h))] if is_drawn => {
                assert!(w >= i32::from(width) * 20 && h >= i32::from(height) * 20);
            },
            [None] if !is_drawn => {},
            _ => panic!("{} by {}: {:?}", width, height, drawn),
        }
    }
}
