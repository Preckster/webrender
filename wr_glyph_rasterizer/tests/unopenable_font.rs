/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! A font whose file cannot be opened or mapped is a font without glyphs, with one line in the
//! log.

#![cfg(all(unix, not(any(target_os = "macos", target_os = "ios"))))]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use api::units::DevicePoint;
use api::{FontInstanceKey, FontKey, FontTemplate, IdNamespace, NativeFontHandle};
use wr_glyph_rasterizer::profiler::GlyphRasterizeProfiler;
use wr_glyph_rasterizer::{
    BaseFontInstance, FontInstance, GlyphKey, GlyphRasterizer, SubpixelDirection,
};

static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Warnings;

impl log::Log for Warnings {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            WARNINGS.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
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
fn a_font_whose_file_cannot_be_opened_or_mapped_has_no_glyphs() {
    log::set_logger(&Warnings).unwrap();
    log::set_max_level(log::LevelFilter::Warn);

    // Several workers, each with a font context of its own that is given every font.
    let workers = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    let mut rasterizer = GlyphRasterizer::new(Arc::new(workers), None, true);
    let namespace = IdNamespace(0);
    let font = |number| FontKey::new(namespace, number);
    let native = |path: &str| {
        FontTemplate::Native(NativeFontHandle {
            path: PathBuf::from(path),
            index: 0,
        })
    };

    // A file that is not there cannot be opened; a directory is opened and cannot be mapped.
    let gone = "/nonexistent/preck-gone.ttf";
    let directory = env!("CARGO_MANIFEST_DIR");
    rasterizer.add_font(font(1), native(gone));
    rasterizer.add_font(font(2), native(directory));
    // The font after them. Adding it returns once every context has had the fonts before.
    rasterizer.add_font(
        font(3),
        native(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../wrench/reftests/text/VeraBd.ttf"
        )),
    );

    let instance = |number| {
        FontInstance::from_base(Arc::new(BaseFontInstance::new(
            FontInstanceKey::new(namespace, number),
            font(number),
            32.0,
            None,
            None,
            Vec::new(),
        )))
    };
    let glyph = rasterizer.get_glyph_index(font(3), 'a').expect("a glyph");
    let keys = [GlyphKey::new(glyph, DevicePoint::zero(), SubpixelDirection::None)];

    for number in [1, 2].iter().copied() {
        assert_eq!(rasterizer.get_glyph_index(font(number), 'a'), None);
        assert!(rasterizer
            .get_glyph_dimensions(&instance(number), glyph)
            .is_none());
        rasterizer.request_glyphs(instance(number), &keys, |_| true);
    }
    rasterizer.request_glyphs(instance(3), &keys, |_| true);

    let mut drawn = Vec::new();
    rasterizer.resolve_glyphs(
        |job, _| drawn.push((job.font.font_key, job.result.is_ok())),
        &mut Profiler,
    );
    drawn.sort();
    assert_eq!(drawn, [(font(1), false), (font(2), false), (font(3), true)]);

    let warnings = WARNINGS.lock().unwrap();
    for path in [gone, directory].iter() {
        let quoted = format!("{:?}", path);
        let lines = warnings.iter().filter(|line| line.contains(&quoted)).count();
        assert_eq!(lines, 1, "one line for {}: {:?}", path, *warnings);
    }
}
