/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Text whose font is not there (any more) is left out of a frame.

use api::{DocumentId, FontInstanceKey, FontKey, IdNamespace};
use api::units::DevicePoint;
use crate::frame_allocator::FrameMemory;
use crate::internal_types::{FrameId, FrameStamp};
use crate::profiler::TransactionProfile;
use crate::renderer::{GpuBufferBuilder, GpuBufferBuilderF, GpuBufferBuilderI};
use crate::resource_cache::ResourceCache;
use glyph_rasterizer::{BaseFontInstance, FontInstance, GlyphKey, SubpixelDirection};
use std::sync::Arc;

#[test]
fn a_glyph_of_a_font_that_is_not_there_is_not_drawn() {
    let namespace = IdNamespace(0);
    let instance = FontInstance::from_base(Arc::new(BaseFontInstance::new(
        FontInstanceKey::new(namespace, 2),
        FontKey::new(namespace, 1),
        32.0,
        Default::default(),
        Default::default(),
        Vec::new(),
    )));
    let glyphs = [GlyphKey::new(5, DevicePoint::zero(), SubpixelDirection::None)];
    let mut profile = TransactionProfile::new();
    let memory = FrameMemory::fallback();
    let mut gpu_buffer = GpuBufferBuilder {
        f32: GpuBufferBuilderF::new(&memory, 0, FrameId::first()),
        i32: GpuBufferBuilderI::new(&memory, 0, FrameId::first()),
    };
    let mut cache = ResourceCache::new_for_testing();

    // The texture cache for testing comes with a frame begun: end it, and begin a later one.
    cache.texture_cache.end_frame(&mut profile);
    let mut stamp = FrameStamp::first(DocumentId::new(namespace, 1));
    stamp.advance();
    stamp.advance();
    cache.begin_frame(stamp, &mut profile);
    cache.request_glyphs(instance.clone(), &glyphs, &mut gpu_buffer.f32);
    cache.block_until_all_resources_added(&mut gpu_buffer, &mut profile);
    cache.fetch_glyphs(
        instance,
        &glyphs,
        &gpu_buffer.f32,
        &mut Vec::new(),
        |_, _, _| panic!("a glyph was drawn"),
    );
}
