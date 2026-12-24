/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Tests for changes that we took from Mozilla's branch `esr153` in December
//! 2026 (the topic `esr153-december` in `PRECK.md`). Those of the image masks
//! and of the planes of a video need what is private in `clip.rs` and
//! `composite.rs`, and are in `clip_mask_kind_tests.rs` and
//! `composite_plane_kind_tests.rs`.

use api::{DirtyRect, ImageDescriptor, ImageDescriptorFlags, ImageFormat, RepeatMode};
use api::units::*;
use crate::device::TextureFilter;
use crate::frame_allocator::FrameMemory;
use crate::gpu_types::UvRectKind;
use crate::image_tiling::repetitions;
use crate::internal_types::FrameId;
use crate::prim_store::NinePatchDescriptor;
use crate::renderer::GpuBufferBuilderF;
use crate::texture_cache::{Eviction, TargetShader, TextureCache, TextureCacheHandle};

/// The parts of a 10 by 10 image that a border with these slices draws.
fn nine_patch_sources(width: i32, height: i32, slice: DeviceIntSideOffsets) -> Vec<[f32; 4]> {
    let descriptor = NinePatchDescriptor {
        width,
        height,
        slice,
        fill: true,
        repeat_horizontal: RepeatMode::Stretch,
        repeat_vertical: RepeatMode::Stretch,
        widths: LayoutSideOffsets::new_all_same(20.0).into(),
    };
    let mut sources = Vec::new();
    descriptor.for_each_segment(
        &LayoutRect::from_size(LayoutSize::new(100.0, 100.0)),
        &mut |_, source, _, _, _| {
            sources.push([source.uv0.x, source.uv0.y, source.uv1.x, source.uv1.y])
        },
    );
    sources
}

#[test]
fn nine_patch_with_honest_slices_draws_nine_parts() {
    let sources = nine_patch_sources(10, 10, DeviceIntSideOffsets::new_all_same(2));
    assert_eq!(sources.len(), 9);
    assert!(sources.contains(&[0.2, 0.2, 0.8, 0.8]));
}

#[test]
fn nine_patch_never_reads_outside_its_image() {
    for slice in [
        DeviceIntSideOffsets::new_all_same(1000),
        DeviceIntSideOffsets::new_all_same(-1000),
        DeviceIntSideOffsets::new(1000, 0, 0, 0),
        DeviceIntSideOffsets::new(0, 1000, 0, 0),
        DeviceIntSideOffsets::new(0, 0, 1000, 0),
        DeviceIntSideOffsets::new(0, 0, 0, 1000),
        DeviceIntSideOffsets::new(-1000, 0, 0, 0),
        DeviceIntSideOffsets::new(0, -1000, 0, 0),
        DeviceIntSideOffsets::new(0, 0, -1000, 0),
        DeviceIntSideOffsets::new(0, 0, 0, -1000),
    ] {
        for source in nine_patch_sources(10, 10, slice) {
            assert!(
                source.iter().all(|edge| (0.0 ..= 1.0).contains(edge)),
                "{:?} reads {:?}", slice, source,
            );
        }
    }
}

#[test]
fn nine_patch_of_an_empty_image_draws_nothing() {
    let slice = DeviceIntSideOffsets::new_all_same(2);
    assert!(nine_patch_sources(0, 10, slice).is_empty());
    assert!(nine_patch_sources(10, 0, slice).is_empty());
    assert!(nine_patch_sources(-10, -10, slice).is_empty());
}

/// How often a pattern of 1 by 1 is repeated in a square with this side.
/// Counts no further than needed, so that a missing limit fails and does not hang.
fn repetitions_in_square(side: f32) -> usize {
    let rect = LayoutRect::from_size(LayoutSize::new(side, side));
    repetitions(&rect, &rect, LayoutSize::new(1.0, 1.0)).take(100_000).count()
}

#[test]
fn pattern_is_repeated_up_to_the_limit() {
    assert_eq!(repetitions_in_square(256.0), 65536);
}

#[test]
fn pattern_with_too_many_repetitions_is_not_drawn() {
    assert_eq!(repetitions_in_square(257.0), 0);
    assert_eq!(repetitions_in_square(1_000_000.0), 0);
}

/// Whether the cache moves an image of this format out of its last texture
/// once there is room in the first one.
fn is_compacted(format: ImageFormat) -> bool {
    let mut texture_cache = TextureCache::new_for_testing(2048, ImageFormat::BGRA8);
    let memory = FrameMemory::fallback();
    let mut gpu_buffer = GpuBufferBuilderF::new(&memory, 0, FrameId::first());

    // More than one texture of the cache holds, for each format asked about.
    let handles: Vec<TextureCacheHandle> = (0 .. 5).map(|_| {
        let mut handle = TextureCacheHandle::invalid();
        texture_cache.request(&handle, &mut gpu_buffer);
        texture_cache.update(
            &mut handle,
            ImageDescriptor::new(512, 512, format, ImageDescriptorFlags::empty()),
            TextureFilter::Linear,
            None,
            [0.0; 4],
            DirtyRect::All,
            &mut gpu_buffer,
            None,
            UvRectKind::Rect,
            Eviction::Manual,
            TargetShader::Default,
            false,
        );
        handle
    }).collect();
    texture_cache.evict_handle(&handles[0]);

    // Each call looks at one kind of texture.
    for _ in 0 .. 12 {
        texture_cache.run_compaction();
    }
    !texture_cache.pending_updates().copies.is_empty()
}

#[test]
fn alpha8_textures_are_compacted() {
    assert!(is_compacted(ImageFormat::R8));
}

#[test]
fn alpha16_textures_are_not_compacted() {
    assert!(!is_compacted(ImageFormat::R16));
}
