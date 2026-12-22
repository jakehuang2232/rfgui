use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use rustc_hash::FxHashSet;

use super::subtree::Subtrees;
use super::*;
use crate::style::{Layout, Length, ParsedValue, PropertyId, Style};
use crate::view::base_component::{
    BoxModelSnapshot, DirtyFlags, Element, ElementTrait, EventTarget, LayoutConstraints,
    LayoutPlacement, Layoutable, Rect, ShadowPaintRecordingCapability,
};
use crate::view::compositor::property_tree::{ClipBehavior, ClipGeometry, PropertyTreeState};
use crate::view::node_arena::Node;
use crate::view::paint::{
    DrawRectOp, PaintChunkFrame, PaintChunkId, PaintChunkRole, PaintContentRevision,
    PaintNodePhase, PaintNodePlan, PaintPayloadIdentity, PaintPropertyScope, RecordedChunk,
    record_surface_dag_frame_artifact, record_surface_dag_frame_artifact_cached,
};
use crate::view::test_support::{commit_child, commit_element, get_element_mut, new_test_arena};

mod incremental_tests;
mod order_tests;

/// A host that is not one of the crate's. It draws a rectangle in every slot.
struct PlanHost {
    id: u64,
    before: Vec<u16>,
    after: Vec<u16>,
    scope: PaintPropertyScope,
    children: Vec<NodeKey>,
    is_transparent: bool,
    /// Changes without anyone knowing.
    is_late: Rc<Cell<bool>>,
    contents_scissor: Option<[u32; 4]>,
}

impl PlanHost {
    fn new(id: u64, before: &[u16], after: &[u16]) -> Self {
        Self {
            id,
            before: before.to_vec(),
            after: after.to_vec(),
            scope: PaintPropertyScope::SelfPaint,
            children: Vec::new(),
            is_transparent: false,
            is_late: Rc::default(),
            contents_scissor: None,
        }
    }

    fn transparent(id: u64) -> Self {
        Self {
            is_transparent: true,
            ..Self::new(id, &[], &[])
        }
    }

    fn chunk(&self, id: PaintChunkId, properties: PropertyTreeState) -> RecordedChunk {
        let rect = DrawRectOp {
            params: Default::default(),
            mode: crate::view::render_pass::draw_rect_pass::RectRenderMode::FillOnly,
        };
        let metadata = PaintChunkMetadata {
            id,
            owner: id.owner,
            frame: PaintChunkFrame::Viewport,
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            properties,
            content_revision: PaintContentRevision {
                self_paint_revision: 1,
                topology_revision: 1,
            },
            payload_identity: PaintPayloadIdentity::None,
        };
        RecordedChunk {
            metadata,
            ops: vec![PaintOp::DrawRect(rect)],
        }
    }
}

impl Layoutable for PlanHost {
    fn measure(&mut self, _constraints: LayoutConstraints, _arena: &mut NodeArena) {}
    fn place(&mut self, _placement: LayoutPlacement, _arena: &mut NodeArena) {}
    fn measured_size(&self) -> (f32, f32) {
        (1.0, 1.0)
    }
    fn set_layout_width(&mut self, _width: f32) {}
    fn set_layout_height(&mut self, _height: f32) {}
}

impl EventTarget for PlanHost {}

impl ElementTrait for PlanHost {
    fn stable_id(&self) -> u64 {
        self.id
    }

    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: self.id,
            parent_id: None,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            border_radius: 0.0,
            should_render: true,
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn shadow_paint_recording_capability(
        &self,
        _arena: &NodeArena,
        _deferred_phase_root: bool,
        _recording_context: &PaintRecordingContext,
    ) -> ShadowPaintRecordingCapability {
        if self.is_transparent {
            ShadowPaintRecordingCapability::Transparent
        } else {
            ShadowPaintRecordingCapability::Recordable
        }
    }

    fn record_shadow_paint_artifact_plan(
        &self,
        owner: NodeKey,
        properties: PropertyTreeState,
        contents_properties: PropertyTreeState,
        _revision: PaintContentRevision,
        _arena: &NodeArena,
        _recording_context: &PaintRecordingContext,
    ) -> Option<PaintNodePlan<RecordedChunk>> {
        let properties = match self.scope {
            PaintPropertyScope::SelfPaint => properties,
            PaintPropertyScope::Contents => contents_properties,
        };
        let chunks = |slots: &[u16], phase| {
            let ids = slots.iter().map(|&slot| PaintChunkId {
                owner,
                scope: self.scope,
                phase,
                slot,
                role: PaintChunkRole::SelfDecoration,
            });
            ids.map(|id| self.chunk(id, properties)).collect()
        };
        Some(PaintNodePlan {
            before_children: chunks(&self.before, PaintNodePhase::BeforeChildren),
            after_children: chunks(&self.after, PaintNodePhase::AfterChildren),
        })
    }

    fn children(&self) -> &[NodeKey] {
        &self.children
    }

    fn sync_children_mirror(&mut self, children: &[NodeKey]) {
        self.children = children.to_vec();
    }

    fn is_deferred_to_root_viewport_render(&self) -> bool {
        self.is_late.get()
    }

    fn contents_clip_geometry(&self) -> Option<ClipGeometry> {
        self.contents_scissor.map(ClipGeometry::Viewport)
    }
}

fn insert(arena: &mut NodeArena, parent: Option<NodeKey>, host: PlanHost) -> NodeKey {
    let key = arena.insert(Node::new(Box::new(host)));
    if let Some(parent) = parent {
        arena.set_parent(key, Some(parent));
        arena.push_child(parent, key);
    }
    key
}

fn synced(arena: &NodeArena, roots: &[NodeKey]) -> (PropertyTrees, PaintGenerationTracker) {
    let mut properties = PropertyTrees::default();
    properties.sync(arena, roots);
    let mut generations = PaintGenerationTracker::default();
    generations.sync(arena, roots, &properties);
    (properties, generations)
}
