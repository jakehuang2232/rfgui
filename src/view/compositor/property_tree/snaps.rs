//! Where every owner meets the pixel grid.

use super::*;
use crate::view::base_component::ElementTrait;

impl PropertyTrees {
    /// `frame` is the layout frame the owner paints in.
    pub(super) fn sync_snap_node(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        element: &dyn ElementTrait,
        parent: Option<NodeKey>,
        frame: Option<LayoutPositionNodeId>,
    ) {
        let (frame, points) = observe(arena, element, frame);
        if frame.is_none() && points != [None, None] {
            self.viewport_snaps.insert(key);
        } else {
            self.viewport_snaps.remove(&key);
        }
        let node = SnapNode {
            parent: parent.map(SnapNodeId),
            frame,
            points,
        };
        let id = SnapNodeId(key);
        if self.snaps.get(&id) != Some(&node) {
            self.snaps.insert(id, node);
        }
    }

    /// The owner moved in the frame it paints in, and nothing else changed.
    pub(super) fn sync_moved_snap_node(
        &mut self,
        arena: &NodeArena,
        key: NodeKey,
        element: &dyn ElementTrait,
    ) {
        let parent = self.snaps.get(&SnapNodeId(key)).map(|node| node.parent);
        let state = self.states.get(&key);
        if let (Some(parent), Some(state)) = (parent, state) {
            let frame = state.paint.layout_position;
            self.sync_snap_node(arena, key, element, parent.map(|id| id.0), frame);
        }
    }

    /// Nothing tells these when something around them moves.
    pub(super) fn sync_viewport_snaps(&mut self, arena: &NodeArena) {
        if self.viewport_snaps.is_empty() {
            return;
        }
        let snaps = &self.snaps;
        self.viewport_snaps
            .retain(|&owner| snaps.contains_key(&SnapNodeId(owner)));
        let owners: Vec<_> = self.viewport_snaps.iter().copied().collect();
        for owner in owners {
            if let Some(node) = arena.get(owner) {
                self.sync_moved_snap_node(arena, owner, node.element.as_ref());
            }
        }
    }
}

/// The element's snap points relative to `frame`. If one of them does not
/// return exactly to itself from there, all are relative to the viewport, so
/// that drawing snaps the very value layout produced.
fn observe(
    arena: &NodeArena,
    element: &dyn ElementTrait,
    frame: Option<LayoutPositionNodeId>,
) -> (Option<LayoutPositionNodeId>, [Option<[f32; 2]>; 2]) {
    let points = element.paint_snap_points(arena);
    if points == [None, None] {
        return (None, points);
    }
    let Some((frame, frame_node)) = frame.and_then(|frame| Some((frame, arena.get(frame.0)?)))
    else {
        return (None, points);
    };
    let bounds = frame_node.element.box_model_snapshot();
    let origin = [bounds.x, bounds.y];
    let mut relative = points;
    for (relative, point) in relative.iter_mut().zip(points) {
        let Some(point) = point else {
            continue;
        };
        let local = [point[0] - origin[0], point[1] - origin[1]];
        if [origin[0] + local[0], origin[1] + local[1]].map(f32::to_bits) != point.map(f32::to_bits)
        {
            return (None, points);
        }
        *relative = Some(local);
    }
    (Some(frame), relative)
}
