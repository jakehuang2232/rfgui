//! Asks the nodes what they draw, except for the subtrees where the answer
//! is known.

use rustc_hash::FxHashSet;

use super::inputs::PropertyInputs;
use super::long_list::ListWalk;
use super::segments::{Phase, groups_of, place, regroup};
use super::{RecordedNode, SceneRecorder, SubtreeFlags, paints_late};
use crate::view::base_component::{
    ElementTrait, RetainedAbsoluteClipModeWitness, ShadowPaintRecordingCapability,
};
use crate::view::compositor::property_tree::{NodePropertyState, ScrollNodeId};
use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::frame_graph::scene::delta::SceneError;
use crate::view::frame_graph::scene::{OrderItem, SegmentId};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::paint::late_viewport_clip::exact_deferred_viewport_self_clip_witness;
use crate::view::paint::{
    PaintChunkFrame, PaintChunkMetadata, PaintContentRevision, PaintNodePlan,
    PaintRecordingContext, RecordedChunk, RetainedChildMaskPlan, backdrop, focus_ring,
    metadata_plan_in_layout_frame,
};

/// How far up a late node looks before it is taken to have changed.
const MAX_LATE_DEPTH: usize = 128;

pub(super) struct Walk<'a> {
    pub recorder: &'a mut SceneRecorder,
    pub arena: &'a NodeArena,
    pub properties: &'a PropertyTrees,
    pub generations: &'a PaintGenerationTracker,
    pub touched: FxHashSet<NodeKey>,
    /// The arena's clock of mutations as the last frame saw it.
    pub last_mutation: Option<u64>,
    pub left_out: &'a mut FxHashSet<NodeKey>,
}

/// What a node is recorded into.
pub(super) struct Parent {
    /// `None` is the scene's root.
    pub key: Option<NodeKey>,
    pub segment: SegmentId,
    pub above: Above,
    /// If the node paints here because it paints late.
    pub late: Option<LatePlace>,
}

/// About the nodes above a late one that nothing is recorded of, as they are
/// hidden.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct LatePlace {
    /// When the last of them changed.
    pub hidden_above: u64,
}

/// About all nodes above one. Hooks can look up the tree.
#[derive(Clone, Copy)]
pub(super) struct Above {
    pub is_changed: bool,
    /// Whether a change would show.
    pub is_tracked: bool,
}

/// The node cannot paint, and is left out.
struct LeftOut;

impl From<SceneError> for LeftOut {
    fn from(_: SceneError) -> Self {
        Self
    }
}

/// The children to walk, in paint order.
#[derive(Default)]
pub(super) struct Children {
    pub keys: Vec<NodeKey>,
    /// How many of them paint before the node's own last chunks.
    pub inner: usize,
}

const INCOMPLETE: SubtreeFlags = SubtreeFlags {
    is_incomplete: true,
    is_in_viewport: false,
};

impl Walk<'_> {
    /// Puts what `key` and the nodes below it draw right after `after`, which
    /// then is that.
    pub(super) fn visit(
        &mut self,
        key: NodeKey,
        parent: &Parent,
        context: &PaintRecordingContext,
        after: &mut Option<OrderItem>,
    ) -> SubtreeFlags {
        if self.left_out.contains(&key) {
            self.recorder.forget_child(key, parent.key);
            return INCOMPLETE;
        }
        let frame = self.recorder.frame;
        if let Some(node) = self.recorder.nodes.get(&key) {
            // Two parents, or one parent twice. It draws once.
            if node.seen == frame {
                return SubtreeFlags::default();
            }
            let old_parent = node.parent;
            if old_parent != parent.key {
                self.recorder.forget_child(key, old_parent);
            }
        }
        if self.is_unchanged(key, parent, context) {
            return self.keep(key, parent, after);
        }
        self.recorder.stats.walked_nodes += 1;

        // Left in place of the node, it says that the walk is in there.
        let placeholder = RecordedNode {
            parent: parent.key,
            seen: frame,
            ..RecordedNode::default()
        };
        let mut node = self
            .recorder
            .nodes
            .insert(key, placeholder)
            .unwrap_or_default();
        let is_new = node.seen == 0;
        node.parent = parent.key;
        node.seen = frame;
        let recorded = self.record(key, &mut node, is_new, parent, context, after);
        self.recorder.nodes.insert(key, node);
        recorded.unwrap_or_else(|LeftOut| {
            self.recorder.forget_child(key, parent.key);
            self.left_out.insert(key);
            INCOMPLETE
        })
    }

    fn is_unchanged(
        &mut self,
        key: NodeKey,
        parent: &Parent,
        context: &PaintRecordingContext,
    ) -> bool {
        let Some(node) = self.recorder.nodes.get(&key) else {
            return false;
        };
        !parent.above.is_changed
            && parent.above.is_tracked
            && !self.touched.contains(&key)
            && !node.subtree.is_incomplete
            && node.inputs.is_as_in(self.arena, key, node.subtree)
            && node.inputs.has_context(context)
            && node.inputs.late == parent.late
            && (parent.late.is_none()
                || node.inputs.clips_to_viewport == self.clips_to_viewport(key))
            && self.recorder.subtrees.observe(self.arena, key).is_closed
    }

    fn clips_to_viewport(&self, key: NodeKey) -> bool {
        exact_deferred_viewport_self_clip_witness(self.arena, key, self.properties).is_some()
    }

    fn keep(
        &mut self,
        key: NodeKey,
        parent: &Parent,
        after: &mut Option<OrderItem>,
    ) -> SubtreeFlags {
        self.recorder.stats.kept_subtrees += 1;
        let Some(node) = self.recorder.nodes.get_mut(&key) else {
            return INCOMPLETE;
        };
        node.seen = self.recorder.frame;
        let (segment, subtree) = (node.segment, node.subtree);
        if let Some(segment) = segment
            && place(&mut self.recorder.scene, segment, parent.segment, after).is_err()
        {
            self.recorder.forget_child(key, parent.key);
            self.left_out.insert(key);
            return INCOMPLETE;
        }
        subtree
    }

    /// Takes in what a late node's ancestors came to since it was recorded.
    pub(super) fn look_above(&mut self, key: NodeKey, above: &mut Above) -> LatePlace {
        let nodes = &self.recorder.nodes;
        let recorded = nodes.get(&key).map_or(0, |node| node.seen);
        let mut hidden_above = 0;
        let mut cursor = self.arena.parent_of(key);
        for _ in 0..MAX_LATE_DEPTH {
            let Some(ancestor) = cursor else {
                return LatePlace { hidden_above };
            };
            match nodes.get(&ancestor) {
                Some(node) => above.is_changed |= node.structure_changed > recorded,
                None => {
                    let revision = self.arena.mutation_revision(ancestor);
                    above.is_changed |= revision.is_none();
                    hidden_above = hidden_above.max(revision.unwrap_or(0));
                }
            }
            let subtrees = &mut self.recorder.subtrees;
            above.is_tracked &= subtrees.observe(self.arena, ancestor).is_tracked;
            cursor = self.arena.parent_of(ancestor);
        }
        above.is_changed = true;
        LatePlace { hidden_above }
    }

    pub(super) fn has_left_out_ancestor(&self, key: NodeKey) -> bool {
        if self.left_out.is_empty() {
            return false;
        }
        let mut seen = FxHashSet::default();
        let mut cursor = self.arena.parent_of(key);
        while let Some(ancestor) = cursor.filter(|ancestor| seen.insert(*ancestor)) {
            if self.left_out.contains(&ancestor) {
                return true;
            }
            cursor = self.arena.parent_of(ancestor);
        }
        false
    }

    fn record(
        &mut self,
        key: NodeKey,
        node: &mut RecordedNode,
        is_new: bool,
        parent: &Parent,
        parent_context: &PaintRecordingContext,
        after: &mut Option<OrderItem>,
    ) -> Result<SubtreeFlags, LeftOut> {
        let arena = self.arena;
        // Read before any hook runs, so that what a hook changes counts.
        let mutation = arena.subtree_mutation_revision(key);
        let translation = arena.subtree_translation_revision(key);
        let live = arena.get(key).ok_or(LeftOut)?;
        let element = live.element.as_ref();
        let stable_id = element.stable_id();
        // A node the property sync or the paint generations missed cannot be
        // placed.
        let states = self.properties.node_state_for(key).ok_or(LeftOut)?;
        let generations = self.generations.local_generations_for(key);
        let generations = generations.ok_or(LeftOut)?;
        let revision = PaintContentRevision {
            self_paint_revision: generations.self_paint_revision,
            topology_revision: generations.topology_revision,
        };
        let mut context = self.own_context(key, element, states, parent, parent_context);

        let capability = if context.is_culled {
            ShadowPaintRecordingCapability::CulledSubtree
        } else {
            element.shadow_paint_recording_capability(arena, parent.late.is_some(), &context)
        };
        let is_culled = matches!(capability, ShadowPaintRecordingCapability::CulledSubtree);
        let draws = match capability {
            ShadowPaintRecordingCapability::CulledSubtree => false,
            ShadowPaintRecordingCapability::Transparent => arena.focus_ring(key).is_some(),
            ShadowPaintRecordingCapability::Recordable => true,
        };
        let culled_at = is_culled.then(|| arena.mutation_revision(key)).flatten();
        let mut is_changed = is_new
            || is_culled != node.inputs.culled_at.is_some()
            || culled_at != node.inputs.culled_at
            || stable_id != node.inputs.stable_id;
        node.inputs.stable_id = stable_id;
        node.inputs.culled_at = culled_at;
        node.inputs.mutation = mutation;
        node.inputs.translation = translation;
        node.inputs.late = parent.late;
        node.inputs.set_context(parent_context);
        node.inputs.properties = PropertyInputs::observe(self.properties, key);
        node.inputs.generations = Some(generations);
        node.inputs.clips_to_viewport = context.deferred_viewport_self_clip.is_some();

        if is_culled && !element.lets_out_descendant() {
            self.recorder.undraw(key, node)?;
            node.note_structure(is_changed, self.recorder.frame);
            node.subtree = SubtreeFlags::default();
            return Ok(node.subtree);
        }
        // What is around the children is not drawn, and hides them with it.
        context.is_culled |= is_culled;
        let mask = draws
            .then(|| element.retained_child_mask_plan(arena, &context))
            .flatten();
        let plan = if draws {
            self.plan(key, node, element, states, revision, &context)
        } else {
            Some(PaintNodePlan::default())
        };
        is_changed |= plan.as_ref().is_some_and(|plan| !node.has_structure(plan));
        node.note_structure(is_changed, self.recorder.frame);
        let (before, after_children) = plan
            .map(|plan| (plan.before_children, plan.after_children))
            .unzip();

        let recorder = &mut *self.recorder;
        if before.is_some() {
            recorder.join_outer_shadows(key, node)?;
        }
        let first = before.as_ref().map(|before| before.first());
        let groups = first.map(|first| first.map(|first| groups_of(&first.metadata)));
        let segment = match node.segment {
            Some(segment) => segment,
            None => {
                let groups = groups.flatten().unwrap_or_default();
                let segment = recorder
                    .scene
                    .insert_segment(parent.segment, *after, groups)?;
                *node.segment.insert(segment)
            }
        };
        if let Some(groups) = groups {
            regroup(&mut recorder.scene, segment, groups.unwrap_or_default())?;
        }
        place(&mut recorder.scene, segment, parent.segment, after)?;

        let mut inside = None;
        let phase = Phase {
            segment,
            shares_segment: true,
            chunks: &mut node.before,
        };
        recorder.sync_phase(phase, before, &mut inside)?;
        let clip = mask
            .as_ref()
            .map(|mask| mask.child_clip(key, states.paint, arena));
        node.has_child_clip = clip.is_some();
        recorder.scene.set_child_clip(key, clip);

        let mut subtree = SubtreeFlags {
            is_incomplete: false,
            is_in_viewport: clip.is_some_and(|clip| clip.groups.layout_position.is_none()),
        };
        // Those of a transparent node paint in the order they are in.
        let has_phases = draws || is_culled;
        let children = self.children(key, element, mask.as_ref(), has_phases, &mut subtree);
        let old = std::mem::take(&mut node.children);
        let is_same_list = *old == *children.keys;
        if !is_same_list {
            self.recorder
                .forget_missing(Some(key), &old, &children.keys);
        }
        let below = Parent {
            key: Some(key),
            segment,
            above: Above {
                is_changed: parent.above.is_changed || is_changed,
                is_tracked: parent.above.is_tracked
                    && self.recorder.subtrees.observe(arena, key).is_tracked,
            },
            late: None,
        };
        // Known before they are walked, so that they are found if this node
        // is left out after all.
        let last = node.long_list.take();
        node.children = if is_same_list {
            old
        } else {
            children.keys.as_slice().into()
        };
        let (inner, count) = (children.inner, children.keys.len());
        let mut below = ListWalk::new(element, below, &context, children);
        self.reuse_list(&mut below, last.filter(|_| is_same_list));
        let mut list = below.new_list();
        self.visit_children(&below, 0..inner, &mut inside, &mut list);
        let phase = Phase {
            segment,
            shares_segment: false,
            chunks: &mut node.after,
        };
        self.recorder
            .sync_phase(phase, after_children, &mut inside)?;
        self.visit_children(&below, inner..count, &mut inside, &mut list);
        subtree.add(list.subtree);
        node.keep_list(&below, list);

        subtree.is_in_viewport |= node
            .chunks()
            .any(|chunk| chunk.frame == PaintChunkFrame::Viewport);
        node.subtree = subtree;
        Ok(subtree)
    }

    /// The context the node records in.
    fn own_context(
        &self,
        key: NodeKey,
        element: &dyn ElementTrait,
        states: NodePropertyState,
        parent: &Parent,
        parent_context: &PaintRecordingContext,
    ) -> PaintRecordingContext {
        let mut context = element.shadow_paint_recording_context(parent_context);
        context.is_frame_root = parent.key.is_none() && parent.late.is_none();
        context.recording_owner = Some(key);
        context.recording_owner_stable_id = Some(element.stable_id());
        let scroll = ScrollNodeId(key);
        context.surface_dag_scroll = (states.descendants.scroll == Some(scroll)).then_some(scroll);
        context.surface_dag_scroll_snapshot = context
            .surface_dag_scroll
            .and_then(|id| self.properties.scroll_snapshot_for(id))
            .map(std::sync::Arc::new);
        context.authoritative_self_clip = self
            .properties
            .authoritative_self_clip_for_owner(key, states.paint);
        context.deferred_viewport_self_clip = parent
            .late
            .and_then(|_| {
                exact_deferred_viewport_self_clip_witness(self.arena, key, self.properties)
            })
            .map(std::sync::Arc::new);
        if context.is_culled {
            let witness = element.retained_absolute_clip_mode_witness(key, self.arena);
            context.is_culled = witness != RetainedAbsoluteClipModeWitness::AnchorParentEscape;
        }
        context
    }

    /// What the node draws, or `None` if that is what it drew before.
    fn plan(
        &mut self,
        key: NodeKey,
        node: &RecordedNode,
        element: &dyn ElementTrait,
        states: NodePropertyState,
        revision: PaintContentRevision,
        context: &PaintRecordingContext,
    ) -> Option<PaintNodePlan<RecordedChunk>> {
        let (paint, contents) = (states.paint, states.descendants);
        // The commands of such a host follow from the metadata. Any other has
        // to say them every time, and so does a node that drew nothing.
        if node.segment.is_some() && element.supports_retained_command_replay() {
            let plan = element.record_shadow_paint_metadata_plan(
                key, paint, contents, revision, self.arena, context,
            );
            // A host with nothing of its own to draw records no chunk; its
            // children still record.
            let mut plan = plan.unwrap_or_default();
            backdrop::insert_metadata(&mut plan, self.arena, key, paint, revision);
            focus_ring::append_metadata(&mut plan, self.arena, key, paint, revision);
            if node.has_metadata(&metadata_plan_in_layout_frame(plan, self.arena)) {
                return None;
            }
        }
        self.recorder.stats.recorded_nodes += 1;
        let plan = element
            .record_shadow_paint_artifact_plan(key, paint, contents, revision, self.arena, context);
        let plan = backdrop::insert_artifact(plan, self.arena, key, paint, revision);
        let plan = focus_ring::owner_artifacts(plan, self.arena, key, paint, revision);
        Some(plan.unwrap_or_default())
    }

    /// Children that escape the node's clip paint after all others. With a
    /// mask they are outside of it as well, and paint after the node's own
    /// last chunks.
    fn children(
        &mut self,
        key: NodeKey,
        element: &dyn ElementTrait,
        mask: Option<&RetainedChildMaskPlan>,
        has_phases: bool,
        subtree: &mut SubtreeFlags,
    ) -> Children {
        let children = element.children();
        let mut walked = Children {
            keys: Vec::with_capacity(children.len()),
            inner: 0,
        };
        if children.is_empty() {
            return walked;
        }
        let has_late = self
            .recorder
            .subtrees
            .observe(self.arena, key)
            .has_late_below(key);
        let is_early = |child: &NodeKey| !has_late || !paints_late(self.arena, *child);
        if let Some(mask) = mask {
            if !has_late && mask.in_scope_children() == children {
                walked.keys.extend_from_slice(children);
                walked.inner = children.len();
                return walked;
            }
            for part in [mask.in_scope_children(), mask.overflow_children()] {
                walked.inner = walked.keys.len();
                let mut rest = children.iter();
                for child in part {
                    // Each part is in the order of the children. What is not
                    // is left out.
                    let mut ahead = rest.clone();
                    if ahead.any(|other| other == child) {
                        rest = ahead;
                        walked.keys.extend(Some(*child).filter(is_early));
                    } else {
                        self.left_out.insert(*child);
                        subtree.is_incomplete = true;
                    }
                }
            }
            return walked;
        }
        let escaping = has_phases
            .then(|| escaping_children(self.arena, element, children))
            .flatten();
        match escaping {
            Some(escaping) => {
                for late in [false, true] {
                    let part = children.iter().zip(&escaping);
                    let part = part.filter(|(_, escapes)| **escapes == late);
                    let part = part.map(|(child, _)| *child).filter(is_early);
                    walked.keys.extend(part);
                }
            }
            None => walked
                .keys
                .extend(children.iter().copied().filter(is_early)),
        }
        walked.inner = walked.keys.len();
        walked
    }
}

/// For a node that paints its children in phases, which of them escape its
/// inner clip. `None` if none does.
fn escaping_children(
    arena: &NodeArena,
    element: &dyn ElementTrait,
    children: &[NodeKey],
) -> Option<Vec<bool>> {
    if !element.retains_absolute_clip_child_phase_order() {
        return None;
    }
    let escapes = |child: &NodeKey| {
        arena.get(*child).is_some_and(|node| {
            let witness = node
                .element
                .retained_absolute_clip_mode_witness(*child, arena);
            witness != RetainedAbsoluteClipModeWitness::Normal
        })
    };
    let escaping: Vec<_> = children.iter().map(escapes).collect();
    escaping.contains(&true).then_some(escaping)
}

impl SceneRecorder {
    /// Takes away everything the node drew.
    fn undraw(&mut self, key: NodeKey, node: &mut RecordedNode) -> Result<(), SceneError> {
        for child in std::mem::take(&mut node.children) {
            self.forget_child(child, Some(key));
        }
        self.chunk_count -= node.before.len() + node.after.len();
        node.before.clear();
        node.after.clear();
        self.outer_shadows.take_if(|shadows| shadows.owner == key);
        if std::mem::take(&mut node.has_child_clip) {
            self.scene.set_child_clip(key, None);
        }
        match node.segment.take() {
            Some(segment) => self.scene.remove_segment(segment),
            None => Ok(()),
        }
    }
}

impl RecordedNode {
    fn note_structure(&mut self, is_changed: bool, frame: u64) {
        if is_changed {
            self.structure_changed = frame;
        }
    }

    pub(super) fn chunks(&self) -> impl Iterator<Item = &PaintChunkMetadata> {
        let chunks = self.before.iter().chain(&self.after);
        chunks.map(|chunk| &chunk.metadata)
    }

    fn matches<T>(
        &self,
        plan: &PaintNodePlan<T>,
        is_same: impl Fn(&PaintChunkMetadata, &T) -> bool,
    ) -> bool {
        self.before.len() == plan.before_children.len()
            && self.after.len() == plan.after_children.len()
            && self
                .chunks()
                .zip(plan.before_children.iter().chain(&plan.after_children))
                .all(|(old, new)| is_same(old, new))
    }

    fn has_metadata(&self, plan: &PaintNodePlan<PaintChunkMetadata>) -> bool {
        self.matches(plan, PaintChunkMetadata::is_same)
    }

    /// Whether the plan has the same chunks, painted in the same frames and
    /// properties, whatever is in them. That is all a recording below may
    /// depend on: a scroll container repainting its scrollbar keeps its rows.
    fn has_structure(&self, plan: &PaintNodePlan<RecordedChunk>) -> bool {
        self.matches(plan, |old, new| {
            let new = &new.metadata;
            old.id == new.id
                && old.owner == new.owner
                && old.frame == new.frame
                && old.properties == new.properties
        })
    }
}
