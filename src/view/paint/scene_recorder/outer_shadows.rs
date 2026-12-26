//! The outer shadows of a clipped element, which its own clip leaves alone.
//! They get a segment without that clip, at the start of the element's.

use super::segments::groups_of;
use super::{RecordedNode, SceneRecorder};
use crate::view::compositor::property_tree::{
    ClipBehavior, ClipNodeId, ClipNodeRole, PropertyTreeState,
};
use crate::view::frame_graph::scene::delta::SceneError;
use crate::view::frame_graph::scene::groups::GroupRefs;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::{CommandId, OrderItem, SegmentId};
use crate::view::node_arena::NodeKey;
use crate::view::paint::{
    PaintChunkMetadata, PaintChunkRole, PaintNodePhase, PaintOp, PaintPayloadIdentity,
    PaintPropertyScope,
};

pub(super) struct OuterShadows {
    pub owner: NodeKey,
    segment: SegmentId,
    /// The first commands of the owner.
    count: usize,
}

#[cfg(test)]
impl OuterShadows {
    pub(super) fn segment(&self) -> SegmentId {
        self.segment
    }
}

impl SceneRecorder {
    /// Splits the shadows off, or puts them back, as the frame needs it. Only
    /// a root that is the one thing drawn counts.
    pub(super) fn sync_outer_shadows(
        &mut self,
        properties: &impl PropertySource,
    ) -> Result<(), SceneError> {
        let mut roots = self.roots.iter().filter(|_| self.chunk_count == 1);
        let wanted =
            roots.find_map(|root| Some((*root, self.outer_shadow_count(*root, properties)?)));
        let split = self.outer_shadows.as_ref();
        if split.map(|split| (split.owner, split.count)) == wanted {
            return Ok(());
        }
        if let Some(owner) = self.outer_shadows.as_ref().map(|split| split.owner)
            && let Some(node) = self.nodes.remove(&owner)
        {
            let joined = self.join_outer_shadows(owner, &node);
            self.nodes.insert(owner, node);
            joined?;
        }
        let Some((owner, count)) = wanted else {
            return Ok(());
        };
        let Some(chunk) = self.nodes.get(&owner).and_then(|node| node.before.first()) else {
            return Ok(());
        };
        let groups = GroupRefs {
            clip: None,
            ..groups_of(&chunk.metadata)
        };
        let segment = self.scene.insert_segment(chunk.segment, None, groups)?;
        let mut after = None;
        for &command in &chunk.commands[..count] {
            let item = OrderItem::Command(command);
            self.scene.move_item(item, segment, after)?;
            after = Some(item);
        }
        self.outer_shadows = Some(OuterShadows {
            owner,
            segment,
            count,
        });
        Ok(())
    }

    /// Puts the shadows back if they are split off `owner`.
    pub(super) fn join_outer_shadows(
        &mut self,
        owner: NodeKey,
        node: &RecordedNode,
    ) -> Result<(), SceneError> {
        let split = self.outer_shadows.take_if(|split| split.owner == owner);
        let (Some(split), Some(chunk)) = (split, node.before.first()) else {
            return Ok(());
        };
        let mut after = None;
        for &command in &chunk.commands[..split.count] {
            let item = OrderItem::Command(command);
            self.scene.move_item(item, chunk.segment, after)?;
            after = Some(item);
        }
        self.scene.remove_segment(split.segment)
    }

    /// How many outer shadows `root` starts with, if it has a clip of its
    /// own, and only that one.
    fn outer_shadow_count(&self, root: NodeKey, properties: &impl PropertySource) -> Option<usize> {
        let [chunk] = self.nodes.get(&root)?.before.as_slice() else {
            return None;
        };
        let count = clipped_shadow_count(&chunk.metadata, properties)?;
        let is_outer_shadow = |id: &CommandId| {
            let command = self.scene.command(*id);
            command.is_some_and(
                |command| matches!(&command.params, PaintOp::PreparedShadow(op) if !op.is_inset()),
            )
        };
        let (shadows, rest) = chunk.commands.split_at_checked(count)?;
        (count > 0 && shadows.iter().all(is_outer_shadow) && !rest.iter().any(is_outer_shadow))
            .then_some(count)
    }
}

fn clipped_shadow_count(
    metadata: &PaintChunkMetadata,
    properties: &impl PropertySource,
) -> Option<usize> {
    if metadata.id.scope != PaintPropertyScope::SelfPaint
        || metadata.id.phase != PaintNodePhase::BeforeChildren
        || metadata.id.slot != 0
    {
        return None;
    }
    let own_clip = |role| ClipNodeId {
        owner: metadata.owner,
        role,
    };
    let self_clip = own_clip(ClipNodeRole::SelfClip);
    let clip = properties.clip(self_clip)?;
    if clip.parent.is_some()
        || clip.behavior != ClipBehavior::Replace
        || clip.generation == 0
        || properties
            .clip(own_clip(ClipNodeRole::ContentsClip))
            .is_some()
        || !metadata.properties.legacy_boundary_eq(PropertyTreeState {
            clip: Some(self_clip),
            ..Default::default()
        })
    {
        return None;
    }

    match (&metadata.id.role, &metadata.payload_identity) {
        (PaintChunkRole::SelfDecoration, PaintPayloadIdentity::PreparedShadows(shadows, _))
        | (PaintChunkRole::ImageContent, PaintPayloadIdentity::ImageWithShadows(_, shadows, _))
        | (PaintChunkRole::SvgContent, PaintPayloadIdentity::SvgWithShadows(_, shadows, _)) => {
            Some(shadows.iter().filter(|shadow| !shadow.is_inset()).count())
        }
        _ => None,
    }
}
