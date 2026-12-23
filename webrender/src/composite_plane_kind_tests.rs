/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The planes of a video that is composited on its own are all of one kind of
//! texture (Mozilla's bug 2094815).

use super::*;
use api::{ExternalImageData, ExternalImageType, IdNamespace, ImageDescriptor};
use api::{ImageDescriptorFlags, ImageFormat};
use crate::internal_types::FrameId;
use crate::resource_cache::{CachedImageData, ImageGeneration};

/// Whether a video with planes of these kinds gets a surface of its own.
fn surface_is_made(kinds: [ImageBufferKind; 3]) -> bool {
    let mut resource_cache = ResourceCache::new_for_testing();
    let mut image_dependencies = [ImageDependency::INVALID; 3];
    for (i, kind) in kinds.into_iter().enumerate() {
        let key = ImageKey::new(IdNamespace(1), i as u32 + 1);
        resource_cache.add_image_template(
            key,
            ImageDescriptor::new(16, 16, ImageFormat::R8, ImageDescriptorFlags::empty()),
            CachedImageData::External(ExternalImageData {
                id: ExternalImageId(i as u64),
                channel_index: i as u8,
                image_type: ExternalImageType::TextureHandle(kind),
                normalized_uvs: false,
            }),
            &DeviceIntRect::from_size(DeviceIntSize::new(16, 16)),
            None,
        );
        image_dependencies[i] = ImageDependency { key, generation: ImageGeneration(0) };
    }

    let surface = ExternalSurfaceDescriptor {
        local_surface_size: LayoutSize::new(16.0, 16.0),
        local_rect: PictureRect::from_size(PictureSize::new(16.0, 16.0)),
        local_clip_rect: PictureRect::from_size(PictureSize::new(16.0, 16.0)),
        clip_rect: DeviceRect::from_size(DeviceSize::new(16.0, 16.0)),
        transform_index: CompositorTransformIndex::INVALID,
        compositor_clip_index: None,
        image_rendering: ImageRendering::Auto,
        z_id: ZBufferId(0),
        dependency: ExternalSurfaceDependency::Yuv {
            image_dependencies,
            color_space: YuvRangedColorSpace::Rec709Narrow,
            format: YuvFormat::PlanarYCbCr,
            channel_bit_depth: 8,
        },
        native_surface_id: None,
        update_params: None,
        external_image_id: None,
        prim_instance_index: PrimitiveInstanceIndex(0),
    };

    let memory = FrameMemory::fallback();
    let mut state = CompositeState::new(
        CompositorKind::Draw {
            max_partial_present_rects: 0,
            draw_previous_partial_present_regions: false,
        },
        16,
        false,
        false,
        &memory,
    );
    let index = state.compute_external_surface_dependencies(
        &surface,
        &image_dependencies,
        3,
        &resource_cache,
        &mut GpuBufferBuilderF::new(&memory, 0, FrameId::first()),
        &mut memory.new_vec(),
    );
    let made = index != ResolvedExternalSurfaceIndex::INVALID;
    assert_eq!(state.external_surfaces.len(), made as usize);
    made
}

#[test]
fn planes_of_one_kind_make_a_surface() {
    use api::ImageBufferKind::*;
    assert!(surface_is_made([Texture2D, Texture2D, Texture2D]));
    assert!(surface_is_made([TextureRect, TextureRect, TextureRect]));
}

#[test]
fn planes_of_different_kinds_make_no_surface() {
    use api::ImageBufferKind::*;
    assert!(!surface_is_made([Texture2D, TextureRect, Texture2D]));
    assert!(!surface_is_made([Texture2D, Texture2D, TextureExternal]));
    assert!(!surface_is_made([TextureExternal, Texture2D, Texture2D]));
}
