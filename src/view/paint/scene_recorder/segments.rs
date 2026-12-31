//! Makes the scene hold exactly what a node just recorded. Chunks and
//! commands are matched by their place, and only what differs changes.

use super::traits::command_traits;
use super::{RecordedPhaseChunk, SceneRecorder};
use crate::view::compositor::property_tree::SnapNodeId;
use crate::view::frame_graph::scene::delta::SceneError;
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame};
use crate::view::frame_graph::scene::{Command, OrderItem, Scene, SegmentId};
use crate::view::paint::{PaintChunkFrame, PaintChunkMetadata, PaintOp, RecordedChunk};

/// The chunks of one node before or after its children.
pub(super) struct Phase<'a> {
    /// The node's.
    pub segment: SegmentId,
    /// Whether the first chunk is right in there.
    pub shares_segment: bool,
    pub chunks: &'a mut Vec<RecordedPhaseChunk>,
}

impl SceneRecorder {
    /// Puts the chunks after `after`, which then is the last of them. `new`
    /// is `None` if they are the same as before.
    pub(super) fn sync_phase(
        &mut self,
        phase: Phase<'_>,
        new: Option<Vec<RecordedChunk>>,
        after: &mut Option<OrderItem>,
    ) -> Result<(), SceneError> {
        let Phase {
            segment,
            shares_segment,
            chunks,
        } = phase;
        let is_shared = |index: usize| shares_segment && index == 0;
        let Some(new) = new else {
            for (index, chunk) in chunks.iter().enumerate() {
                if is_shared(index) {
                    self.skip_commands(segment, chunk, after);
                } else {
                    place(&mut self.scene, chunk.segment, segment, after)?;
                }
            }
            return Ok(());
        };

        while chunks.len() > new.len() {
            let index = chunks.len() - 1;
            let Some(gone) = chunks.pop() else {
                break;
            };
            self.chunk_count -= 1;
            if is_shared(index) {
                for command in gone.commands {
                    self.scene.remove_command(command)?;
                }
            } else {
                self.scene.remove_segment(gone.segment)?;
            }
        }
        // Nearly always one, for which growing makes room for four.
        chunks.reserve_exact(new.len().saturating_sub(chunks.len()));
        for (index, RecordedChunk { metadata, ops }) in new.into_iter().enumerate() {
            let groups = groups_of(&metadata);
            if let Some(chunk) = chunks.get_mut(index) {
                chunk.metadata = metadata;
            } else {
                let own = if is_shared(index) {
                    segment
                } else {
                    self.scene.insert_segment(segment, *after, groups)?
                };
                chunks.push(RecordedPhaseChunk {
                    segment: own,
                    metadata,
                    commands: Vec::new(),
                });
                self.chunk_count += 1;
            }
            let chunk = &mut chunks[index];
            if !is_shared(index) {
                regroup(&mut self.scene, chunk.segment, groups)?;
                place(&mut self.scene, chunk.segment, segment, after)?;
            }
            self.sync_commands(chunk, ops)?;
            if is_shared(index) {
                self.skip_commands(segment, chunk, after);
            }
        }
        Ok(())
    }

    /// Moves `after` behind the commands that are right in `segment`.
    fn skip_commands(
        &self,
        segment: SegmentId,
        chunk: &RecordedPhaseChunk,
        after: &mut Option<OrderItem>,
    ) {
        let Some(last) = chunk.commands.last() else {
            return;
        };
        let last = OrderItem::Command(*last);
        *after = match self.scene.parent(last) {
            // Outer shadows only.
            Some(shadows) if shadows != segment => Some(OrderItem::Segment(shadows)),
            _ => Some(last),
        };
    }

    pub(super) fn sync_commands(
        &mut self,
        chunk: &mut RecordedPhaseChunk,
        ops: Vec<PaintOp>,
    ) -> Result<(), SceneError> {
        for id in chunk.commands.drain(ops.len().min(chunk.commands.len())..) {
            self.scene.remove_command(id)?;
        }
        let mut after = None;
        for (index, op) in ops.into_iter().enumerate() {
            let traits = command_traits(chunk.metadata.owner, chunk.metadata.bounds, &op);
            let old = chunk.commands.get(index).copied();
            let is_same = old
                .and_then(|id| self.scene.command(id))
                .is_some_and(|old| old.traits == traits && old.params == op);
            let id = match old {
                Some(id) if is_same => id,
                _ => {
                    self.last_content.0 += 1;
                    let new = Command {
                        traits,
                        content: self.last_content,
                        params: op,
                    };
                    if let Some(id) = old {
                        self.scene.update_content(id, new)?;
                        id
                    } else {
                        let id = self.scene.insert_command(chunk.segment, after, new)?;
                        chunk.commands.push(id);
                        id
                    }
                }
            };
            after = Some(OrderItem::Command(id));
        }
        Ok(())
    }
}

pub(super) fn groups_of(chunk: &PaintChunkMetadata) -> GroupRefs {
    let frame = match chunk.frame {
        PaintChunkFrame::Layout => SegmentFrame::Layout,
        PaintChunkFrame::Viewport => SegmentFrame::Viewport,
    };
    GroupRefs::new(chunk.properties, frame, Some(SnapNodeId(chunk.owner)))
}

pub(super) fn regroup(
    scene: &mut Scene<PaintOp>,
    segment: SegmentId,
    groups: GroupRefs,
) -> Result<(), SceneError> {
    if scene.groups(segment) != Some(groups) {
        scene.regroup(segment, groups)?;
    }
    Ok(())
}

/// Makes `segment` the one right after `after` in `parent`, and `after` that
/// segment.
pub(super) fn place(
    scene: &mut Scene<PaintOp>,
    segment: SegmentId,
    parent: SegmentId,
    after: &mut Option<OrderItem>,
) -> Result<(), SceneError> {
    let item = OrderItem::Segment(segment);
    if scene.previous(item) != *after {
        scene.move_item(item, parent, *after)?;
    }
    *after = Some(item);
    Ok(())
}
