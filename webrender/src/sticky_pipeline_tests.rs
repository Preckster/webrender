/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! A sticky frame belongs to the pipeline whose display list is being built
//! (Mozilla's bug 2094614), as scroll frames and reference frames do.

use api::{ApiHitTester, ClipChainId, DebugFlags, DisplayListBuilder, Epoch, IdNamespace};
use api::{PipelineId, PrimitiveFlags, SpatialId, SpatialTreeItem, StickyFrameDescriptor};
use api::units::*;
use crate::hit_test::SharedHitTester;
use crate::render_backend::SceneView;
use crate::scene::{BuiltScene, Scene, SceneProperties, SceneStats};
use crate::scene_builder_thread::Interners;
use crate::scene_building::{SceneBuilder, SceneRecycler};
use crate::spatial_tree::{SceneSpatialTree, SpatialTree};
use glyph_rasterizer::SharedFontResources;
use std::sync::Arc;

const BUILT: PipelineId = PipelineId(1, 1);
const OTHER: PipelineId = PipelineId(2, 1);

/// Builds a scene of the pipeline `BUILT` with one sticky frame whose id
/// carries `id_pipeline`, and returns the pipelines that a hit test on an item
/// in that frame names.
fn pipelines_hit_in_sticky_frame(id_pipeline: PipelineId) -> Vec<PipelineId> {
    let rect = LayoutRect::from_size(LayoutSize::new(100.0, 100.0));
    let sticky_id = SpatialId::new(100, id_pipeline);

    let mut builder = DisplayListBuilder::new(BUILT);
    builder.begin();
    builder.push_spatial_tree_item(&SpatialTreeItem::StickyFrame(StickyFrameDescriptor {
        id: sticky_id,
        parent_spatial_id: SpatialId::root_scroll_node(BUILT),
        bounds: rect,
        ..Default::default()
    }));
    builder.push_hit_test(
        rect,
        ClipChainId::INVALID,
        sticky_id,
        PrimitiveFlags::default(),
        (7, 0),
    );
    let (pipeline_id, display_list) = builder.end();

    let mut scene = Scene::new();
    scene.set_root_pipeline_id(pipeline_id);
    scene.set_display_list(pipeline_id, Epoch(0), display_list);

    let mut scene_spatial_tree = SceneSpatialTree::new();
    let mut built = SceneBuilder::build(
        &scene,
        None,
        SharedFontResources::new(IdNamespace(0)),
        &SceneView {
            device_rect: DeviceIntRect::from_size(DeviceIntSize::new(100, 100)),
            quality_settings: Default::default(),
        },
        &BuiltScene::empty().config,
        &mut Interners::default(),
        &mut scene_spatial_tree,
        &mut SceneRecycler::new(),
        &SceneStats::empty(),
        DebugFlags::empty(),
    );

    let mut spatial_tree = SpatialTree::new();
    spatial_tree.apply_updates(scene_spatial_tree.end_frame_and_get_pending_updates());
    spatial_tree.update_tree(&SceneProperties::new());

    let hit_tester = SharedHitTester::new();
    hit_tester.update(Arc::new(built.create_hit_tester(&spatial_tree)));
    hit_tester
        .hit_test(WorldPoint::new(50.0, 50.0))
        .items
        .iter()
        .map(|item| item.pipeline)
        .collect()
}

#[test]
fn sticky_frame_has_the_pipeline_of_its_display_list() {
    assert_eq!(pipelines_hit_in_sticky_frame(BUILT), [BUILT]);
}

#[test]
fn sticky_frame_does_not_take_the_pipeline_of_its_id() {
    assert_eq!(pipelines_hit_in_sticky_frame(OTHER), [BUILT]);
}
