/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! What the glyph rasteriser keeps for a font instance goes with the instance and with its font.

use api::{DocumentId, FontInstanceKey, FontKey, IdNamespace};
use api::units::DevicePoint;
use crate::frame_allocator::FrameMemory;
use crate::internal_types::{FrameId, FrameStamp};
use crate::profiler::TransactionProfile;
use crate::render_api::{AddFont, ResourceUpdate};
use crate::renderer::{GpuBufferBuilder, GpuBufferBuilderF, GpuBufferBuilderI};
use crate::resource_cache::ResourceCache;
use glyph_rasterizer::{BaseFontInstance, FontInstance, GlyphKey, SubpixelDirection};
use std::sync::Arc;

const PAGES: u32 = 200;

/// Draws text in one instance after the other and deletes what `deleted` names after each.
/// Returns how many hinting instances the rasteriser still has.
fn left_after_pages(deleted: impl Fn(FontKey, FontInstanceKey) -> ResourceUpdate, a_font_each: bool) -> usize {
    let namespace = IdNamespace(0);
    let data = Arc::new(include_bytes!("../../wrench/reftests/text/VeraBd.ttf").to_vec());
    let mut profile = TransactionProfile::new();
    let memory = FrameMemory::fallback();
    let mut gpu_buffer = GpuBufferBuilder {
        f32: GpuBufferBuilderF::new(&memory, 0, FrameId::first()),
        i32: GpuBufferBuilderI::new(&memory, 0, FrameId::first()),
    };
    let mut cache = ResourceCache::new_for_testing();
    cache.texture_cache.end_frame(&mut profile);
    let mut stamp = FrameStamp::first(DocumentId::new(namespace, 1));
    stamp.advance();

    let glyphs = [GlyphKey::new(40, DevicePoint::zero(), SubpixelDirection::None)];
    for page in 1 ..= PAGES {
        let font_key = FontKey::new(namespace, if a_font_each { page } else { 1 });
        let instance_key = FontInstanceKey::new(namespace, page);
        if a_font_each || page == 1 {
            let add = ResourceUpdate::AddFont(AddFont::Raw(font_key, data.clone(), 0));
            cache.post_scene_building_update(vec![add], &mut profile);
        }
        let base = Arc::new(BaseFontInstance::new(
            instance_key,
            font_key,
            16.0,
            Default::default(),
            Default::default(),
            Vec::new(),
        ));
        cache.get_fonts().instances.add_font_instance(base.clone());

        stamp.advance();
        cache.begin_frame(stamp, &mut profile);
        cache.request_glyphs(FontInstance::from_base(base), &glyphs, &mut gpu_buffer.f32);
        cache.block_until_all_resources_added(&mut gpu_buffer, &mut profile);
        assert!(cache.hinting_instance_count() > 0, "no hinting instance was made");
        cache.end_frame(&mut profile);
        cache.post_scene_building_update(vec![deleted(font_key, instance_key)], &mut profile);
    }

    // The rasteriser lets go at the end of a frame's glyphs.
    stamp.advance();
    cache.begin_frame(stamp, &mut profile);
    cache.block_until_all_resources_added(&mut gpu_buffer, &mut profile);
    cache.hinting_instance_count()
}

#[test]
fn a_deleted_instance_leaves_nothing_in_the_rasteriser() {
    assert_eq!(left_after_pages(|_, instance| ResourceUpdate::DeleteFontInstance(instance), false), 0);
}

#[test]
fn a_deleted_font_leaves_nothing_in_the_rasteriser() {
    assert_eq!(left_after_pages(|font, _| ResourceUpdate::DeleteFont(font), true), 0);
}
