/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! An image mask is drawn only from an ordinary 2D texture (Mozilla's bug
//! 2095168).

use super::*;
use api::{ExternalImageId, IdNamespace, ImageDescriptor, ImageDescriptorFlags, ImageFormat};
use crate::frame_allocator::FrameMemory;
use crate::internal_types::FrameId;
use crate::resource_cache::CachedImageData;

/// Whether a clip whose mask is a texture of this kind is used.
fn mask_is_used(kind: ImageBufferKind) -> bool {
    let image = ImageKey::new(IdNamespace(1), 1);
    let mut resource_cache = ResourceCache::new_for_testing();
    resource_cache.add_image_template(
        image,
        ImageDescriptor::new(16, 16, ImageFormat::BGRA8, ImageDescriptorFlags::empty()),
        CachedImageData::External(ExternalImageData {
            id: ExternalImageId(1),
            channel_index: 0,
            image_type: ExternalImageType::TextureHandle(kind),
            normalized_uvs: false,
        }),
        &DeviceIntRect::from_size(DeviceIntSize::new(16, 16)),
        None,
    );

    let rect = LayoutRect::from_size(LayoutSize::new(16.0, 16.0));
    let node = ClipNode {
        item: ClipItem {
            kind: ClipItemKind::Image { image, polygon_handle: None },
        },
    };
    let info = ClipNodeInfo {
        conversion: ClipSpaceConversion::Local,
        handle: ClipDataHandle::INVALID,
        spatial_node_index: SpatialNodeIndex::INVALID,
        clip_rect: rect,
    };
    let memory = FrameMemory::fallback();
    let mut mask_tiles = Vec::new();
    let instance = info.create_instance(
        &node,
        &rect,
        &mut GpuBufferBuilderF::new(&memory, 0, FrameId::first()),
        &mut resource_cache,
        &mut mask_tiles,
        &SpatialTree::new(),
        &mut RenderTaskGraphBuilder::new(),
        false,
    );
    assert_eq!(instance.is_some(), !mask_tiles.is_empty());
    instance.is_some()
}

#[test]
fn mask_from_a_2d_texture_is_used() {
    assert!(mask_is_used(ImageBufferKind::Texture2D));
}

#[test]
fn mask_from_another_kind_of_texture_is_not_used() {
    assert!(!mask_is_used(ImageBufferKind::TextureRect));
    assert!(!mask_is_used(ImageBufferKind::TextureExternal));
}
