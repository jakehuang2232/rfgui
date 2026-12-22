//! The frame graph's scene and its resolved values, against recordings.

use slotmap::SlotMap;

use super::*;
use crate::view::frame_graph::scene::{OrderItem, Scene, SegmentId};
use crate::view::paint::scene_adapter::{AdapterProblem, SceneAdapter};

mod adapter_tests;
pub(super) mod frames;
pub(super) mod planner;
pub(super) mod resolve_tests;
pub(super) mod targets_tests;

/// SplitMix64.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    pub(crate) fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    /// Anything but whole pixels.
    fn length(&mut self) -> f32 {
        self.below(4000) as f32 * 0.137 - 200.0
    }

    fn point(&mut self) -> [f32; 2] {
        [self.length(), self.length()]
    }
}

fn keys(count: usize) -> Vec<NodeKey> {
    let mut nodes = SlotMap::<NodeKey, ()>::with_key();
    (0..count).map(|_| nodes.insert(())).collect()
}

fn segments(scene: &Scene<PaintOp>) -> Vec<SegmentId> {
    let segments = scene.paint_order().filter_map(|item| match item {
        OrderItem::Segment(id) => Some(id),
        OrderItem::Command(_) => None,
    });
    segments.collect()
}
