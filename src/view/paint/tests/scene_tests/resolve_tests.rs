//! The resolver against [`Reference`], bit for bit.

use glam::{Mat4, Vec2};
use rustc_hash::FxHashSet;

use super::*;
use crate::view::base_component::{
    ScrollAxisSnapshot, ScrollbarInteractionWitness, ScrollbarOverlayWitness,
    ScrollbarPaintStateWitness, Size, snap_to_device_pixel,
};
use crate::view::compositor::property_tree::{
    ClipGeometry, LayoutPositionNodeId, LayoutPositionNodeSnapshot, ScrollNodeId,
    ScrollNodeSnapshot, SnapNode, SnapNodeId, SpatialPositionReference, TransformNodeId,
    TransformNodeSnapshot, VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::groups::GroupId;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::error::ResolveError;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::paint::scene_recorder::recorded_frame::ArtifactProperties;
use crate::view::paint::tests::retained_acceptance_fixtures::Scene as Recorded;
use crate::view::paint::tests::translation_invariance_tests::hosted;

pub(super) const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
pub(in crate::view::paint::tests) const HOST_OFFSETS: [[f32; 2]; 3] =
    [[0.0, 0.0], [12.0, -5.0], [0.3, 7.45]];
pub(in crate::view::paint::tests) const INCOMING: [u32; 4] = [4, 6, 60, 40];

pub(super) fn flat(artifact: &RecordedFrame) -> FlatScene {
    let mut scene = FlatScene::default();
    scene.update(artifact, &ArtifactProperties::new(artifact));
    scene
}

fn point_bits(point: [f32; 2]) -> [u32; 2] {
    point.map(f32::to_bits)
}

/// What the resolver has to find, worked out again for every question. It
/// adds in the same order, so the results have the same bits.
struct Reference<'a> {
    artifact: &'a RecordedFrame,
    scale: f32,
}

impl Reference<'_> {
    fn layout_position(&self, owner: NodeKey) -> Vec2 {
        let mut nodes = self.artifact.layout_position_nodes.iter();
        let node = nodes.find(|node| node.owner == owner).unwrap();
        let mut position = match node.reference {
            SpatialPositionReference::Viewport | SpatialPositionReference::LayoutParent(None) => {
                return node.translation_at_scroll_zero;
            }
            SpatialPositionReference::LayoutParent(Some(parent)) => {
                let mut nodes = self.artifact.layout_position_nodes.iter();
                let above = nodes.find(|node| node.owner == parent).unwrap();
                self.layout_position(parent) + above.child_reference_offset_at_scroll_zero
            }
            SpatialPositionReference::Anchor(anchor) => self.frame_origin(anchor),
        };
        if let Some(scroll) = node.reference_scroll {
            position -= self.scroll(scroll).offset;
        }
        position + node.translation_at_scroll_zero
    }

    fn visual_offset(&self, owner: NodeKey) -> Vec2 {
        let mut nodes = self.artifact.visual_offset_nodes.iter();
        let node = nodes.find(|node| node.owner == owner).unwrap();
        let above = node
            .parent
            .map_or(Vec2::ZERO, |id| self.visual_offset(id.0));
        above + node.offset
    }

    fn frame_origin(&self, owner: NodeKey) -> Vec2 {
        self.layout_position(owner) + self.visual_offset(owner)
    }

    fn scroll(&self, id: ScrollNodeId) -> &ScrollNodeSnapshot {
        let mut nodes = self.artifact.scroll_nodes.iter();
        nodes.find(|node| node.id == id).unwrap()
    }

    fn snap_offset(&self, owner: NodeKey, start: [f32; 2]) -> [f32; 2] {
        let mut nodes = self.artifact.owner_nodes.iter();
        let node = nodes.find(|node| node.owner == owner).unwrap();
        let mut offset = match node.parent {
            Some(parent) => self.snap_offset(parent, start),
            None => start,
        };
        let mut nodes = self.artifact.snap_nodes.iter();
        let Some((_, snap)) = nodes.find(|(snapped, _)| *snapped == owner) else {
            return offset;
        };
        let frame = snap.frame.map(|frame| self.frame_origin(frame.0));
        let frame = frame.unwrap_or(Vec2::ZERO).to_array();
        for point in snap.points.into_iter().flatten() {
            for axis in 0..2 {
                let point = frame[axis] + point[axis];
                let painted = point + offset[axis];
                offset[axis] += snap_to_device_pixel(painted, self.scale) - painted;
            }
        }
        offset
    }

    fn placement(&self, chunk: &PaintChunk) -> SegmentPlacement {
        let origin = match chunk.frame {
            PaintChunkFrame::Layout => {
                Some(self.frame_origin(chunk.properties.layout_position.unwrap().0))
            }
            PaintChunkFrame::Viewport => {
                let mut scrolled = Vec2::ZERO;
                let mut next = chunk.properties.scroll;
                while let Some(id) = next {
                    scrolled += self.scroll(id).offset;
                    next = self.scroll(id).parent;
                }
                (scrolled != Vec2::ZERO).then_some(-scrolled)
            }
        };
        let snap = self.snap_offset(chunk.owner, [0.0; 2]);
        SegmentPlacement {
            origin: origin.map(|at| at.to_array()),
            snap: Some(snap).filter(|snap| point_bits(*snap) != [0; 2]),
        }
    }

    /// Left, top, right and bottom of what the clip chain leaves visible, and
    /// whether that is under the incoming scissor too.
    fn clip(&self, leaf: Option<ClipNodeId>) -> ([u32; 4], bool) {
        let everything = [0, 0, u32::MAX, u32::MAX];
        let Some(leaf) = leaf else {
            return (everything, true);
        };
        let mut nodes = self.artifact.clip_nodes.iter();
        let node = nodes.find(|node| node.id == leaf).unwrap();
        let origin = if node.geometry.is_owner_local() {
            self.frame_origin(node.owner)
        } else {
            Vec2::ZERO
        };
        let placed = node.geometry.placed_at(origin).unwrap();
        let own = edges(placed.viewport_scissor().unwrap());
        match node.behavior {
            ClipBehavior::Replace => (own, false),
            ClipBehavior::Intersect => {
                let (above, is_under_incoming) = self.clip(node.parent);
                (shared(above, own), is_under_incoming)
            }
        }
    }

    fn clip_area(&self, leaf: Option<ClipNodeId>, incoming: Option<[u32; 4]>) -> ClipArea {
        let (mut area, is_under_incoming) = self.clip(leaf);
        let incoming = incoming.filter(|_| is_under_incoming);
        if let Some(incoming) = incoming {
            area = shared(area, edges(incoming));
        }
        let [left, top, right, bottom] = area;
        if leaf.is_none() && incoming.is_none() {
            ClipArea::Unclipped
        } else if left >= right || top >= bottom {
            ClipArea::Empty
        } else {
            ClipArea::Scissor([left, top, right - left, bottom - top])
        }
    }

    fn transform(&self, node: &TransformNodeSnapshot) -> Mat4 {
        let origin = self.frame_origin(node.owner).extend(0.0) + node.local_origin;
        Mat4::from_translation(origin) * node.local_matrix * Mat4::from_translation(-origin)
    }

    fn host_delta(&self, owner: NodeKey, host: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.snap_offset(owner, host);
        let [at_zero_x, at_zero_y] = self.snap_offset(owner, [0.0; 2]);
        [x - at_zero_x, y - at_zero_y]
    }
}

fn edges([x, y, width, height]: [u32; 4]) -> [u32; 4] {
    [x, y, x + width, y + height]
}

fn shared(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let [left, top, right, bottom] = a;
    [
        left.max(b[0]),
        top.max(b[1]),
        right.min(b[2]),
        bottom.min(b[3]),
    ]
}

fn placement_bits(placement: SegmentPlacement) -> [Option<[u32; 2]>; 2] {
    [placement.origin, placement.snap].map(|step| step.map(point_bits))
}

fn assert_matches_reference(
    label: &str,
    artifact: &RecordedFrame,
    properties: &impl PropertySource,
) {
    let adapter = flat(artifact);
    let scene = adapter.scene();
    let segments = segments(scene);
    for scale in SCALES {
        let label = format!("{label} at {scale}");
        let reference = Reference { artifact, scale };
        let mut resolver = Resolver::new(properties, scale);
        for (index, &segment) in segments.iter().enumerate() {
            // Only a frame of one chunk splits it.
            let chunk = if artifact.chunks.len() == 1 { 0 } else { index };
            let chunk = &artifact.chunks[chunk];
            let placed = resolver.placement(&scene.groups(segment).unwrap()).unwrap();
            assert_eq!(
                placement_bits(placed),
                placement_bits(reference.placement(chunk)),
                "{label}: {:?}",
                chunk.id
            );
        }
        let leaves = artifact.clip_nodes.iter().map(|clip| Some(clip.id));
        for leaf in leaves.chain([None]) {
            let folded = resolver.folded_clip(leaf).unwrap();
            for incoming in [None, Some(INCOMING)] {
                assert_eq!(
                    folded.within(incoming),
                    reference.clip_area(leaf, incoming),
                    "{label}: {leaf:?} in {incoming:?}"
                );
            }
        }
        for node in &artifact.transform_nodes {
            let matrix = resolver.transform(node.id).unwrap().matrix;
            let bits = |matrix: Mat4| matrix.to_cols_array().map(f32::to_bits);
            assert_eq!(
                bits(matrix),
                bits(reference.transform(node)),
                "{label}: {:?}",
                node.id
            );
        }
        for host in HOST_OFFSETS {
            for node in &artifact.owner_nodes {
                let delta = resolver.host_delta(Some(SnapNodeId(node.owner)), host);
                assert_eq!(
                    point_bits(delta.unwrap()),
                    point_bits(reference.host_delta(node.owner, host)),
                    "{label}: {:?} in a host at {host:?}",
                    node.owner
                );
            }
        }
    }
}

/// Recordings with nested scrolls, anchors, transforms, self clips and
/// contents clips, at whole and fractional positions.
pub(in crate::view::paint::tests) fn recordings() -> Vec<(String, PropertyTrees, RecordedFrame)> {
    let mut recordings = Vec::new();
    for scene in Recorded::ALL {
        for at in [[20.0, 10.0], [22.5, 10.25]] {
            let (trees, artifact) = hosted(scene).place(at);
            recordings.push((format!("{scene:?} at {at:?}"), trees, artifact));
        }
    }
    let (arena, root, _, _, trees, generations) = nested_scroll_plan_fixture();
    let artifact = record_surface_dag_frame_artifact(&arena, &[root], &trees, &generations);
    recordings.push(("nested scrolls".into(), trees, artifact));
    let (arena, roots, trees, generations) = native_scroll_forest_plan_fixture();
    let artifact = record_surface_dag_frame_artifact(&arena, &roots, &trees, &generations);
    recordings.push(("scroll forest".into(), trees, artifact));
    recordings
}

#[test]
fn recordings_resolve_to_the_reference() {
    for (label, trees, mut artifact) in recordings() {
        // The live trees and the recorded copy hold the same nodes.
        assert_matches_reference(&label, &artifact, &trees);
        assert_matches_reference(&label, &artifact, &ArtifactProperties::new(&artifact));
        // As in the middle of layout transitions.
        for (index, node) in artifact.visual_offset_nodes.iter_mut().enumerate() {
            node.offset += Vec2::new(0.3, -1.7) * (index + 1) as f32;
        }
        let label = format!("{label}, moving");
        assert_matches_reference(&label, &artifact, &ArtifactProperties::new(&artifact));
    }
}

/// An artifact with every kind of property node, referring to each other at
/// random but never in a circle. It draws nothing.
fn random_artifact(random: &mut Random) -> RecordedFrame {
    let owners = keys(24);
    let mut artifact = RecordedFrame::default();
    let mut scrolls = Vec::<ScrollNodeId>::new();
    let mut clips = Vec::<ClipNodeId>::new();
    for (index, &owner) in owners.iter().enumerate() {
        let earlier = |random: &mut Random| {
            (index > 0 && !random.one_in(6)).then(|| owners[random.below(index)])
        };
        let parent = earlier(random);
        if random.one_in(3) {
            let id = ScrollNodeId(owner);
            let parent = pick(random, &scrolls);
            let offset = Vec2::from(random.point());
            artifact.scroll_nodes.push(scroll_node(id, parent, offset));
            scrolls.push(id);
        }
        let reference = match random.below(4) {
            0 => SpatialPositionReference::Viewport,
            1 => match earlier(random) {
                Some(anchor) => SpatialPositionReference::Anchor(anchor),
                None => SpatialPositionReference::Viewport,
            },
            _ => SpatialPositionReference::LayoutParent(parent),
        };
        let reference_scroll = match reference {
            SpatialPositionReference::LayoutParent(Some(parent)) => {
                Some(ScrollNodeId(parent)).filter(|id| scrolls.contains(id))
            }
            _ => None,
        };
        artifact
            .layout_position_nodes
            .push(LayoutPositionNodeSnapshot {
                id: LayoutPositionNodeId(owner),
                owner,
                reference,
                reference_scroll,
                translation_at_scroll_zero: random.point().into(),
                child_reference_offset_at_scroll_zero: random.point().into(),
                generation: 1,
            });
        artifact.visual_offset_nodes.push(VisualOffsetNodeSnapshot {
            id: VisualOffsetNodeId(owner),
            owner,
            parent: parent.map(VisualOffsetNodeId),
            offset: random.point().into(),
            generation: 1,
        });
        if random.one_in(2) {
            let replaces = random.one_in(4);
            let id = ClipNodeId {
                owner,
                role: if replaces {
                    ClipNodeRole::SelfClip
                } else {
                    ClipNodeRole::ContentsClip
                },
            };
            let [x, y] = random.point();
            let geometry = if random.one_in(4) {
                ClipGeometry::Viewport([20, 10, 300, 200])
            } else {
                ClipGeometry::OwnerLocal(Rect {
                    x,
                    y,
                    width: random.below(500) as f32 * 1.3,
                    height: random.below(500) as f32 * 1.3,
                })
            };
            artifact.clip_nodes.push(ClipNodeSnapshot {
                id,
                owner,
                parent: pick(random, &clips),
                geometry,
                behavior: if replaces {
                    ClipBehavior::Replace
                } else {
                    ClipBehavior::Intersect
                },
                mask_scope: None,
                generation: 1,
            });
            clips.push(id);
        }
        if random.one_in(3) {
            artifact.transform_nodes.push(TransformNodeSnapshot {
                id: TransformNodeId(owner),
                owner,
                parent: None,
                local_matrix: Mat4::from_rotation_z(random.length()),
                local_origin: Vec2::from(random.point()).extend(random.length()),
                local_generation: 1,
                generation: 1,
            });
        }
        let mut point = || (!random.one_in(3)).then(|| random.point());
        let points = [point(), point()];
        let snap = SnapNode {
            parent: parent.map(SnapNodeId),
            frame: earlier(random).map(LayoutPositionNodeId),
            points,
        };
        artifact.snap_nodes.push((owner, snap));
        artifact.owner_nodes.push(PaintOwnerSnapshot {
            owner,
            parent,
            child_clip: None,
        });
        artifact.chunks.push(PaintChunk {
            id: PaintChunkId {
                owner,
                scope: PaintPropertyScope::SelfPaint,
                phase: PaintNodePhase::BeforeChildren,
                slot: 0,
                role: PaintChunkRole::SelfDecoration,
            },
            owner,
            op_range: 0..0,
            frame: if random.one_in(3) {
                PaintChunkFrame::Viewport
            } else {
                PaintChunkFrame::Layout
            },
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            properties: PropertyTreeState {
                clip: pick(random, &clips),
                scroll: pick(random, &scrolls),
                layout_position: Some(LayoutPositionNodeId(earlier(random).unwrap_or(owner))),
                ..PropertyTreeState::default()
            },
            content_revision: PaintContentRevision {
                self_paint_revision: 1,
                topology_revision: 1,
            },
            payload_identity: PaintPayloadIdentity::None,
        });
    }
    // Stores are not sorted by parent.
    artifact.layout_position_nodes.reverse();
    artifact.visual_offset_nodes.reverse();
    artifact.scroll_nodes.reverse();
    artifact.clip_nodes.reverse();
    artifact.owner_nodes.reverse();
    artifact
}

fn pick<T: Copy>(random: &mut Random, items: &[T]) -> Option<T> {
    (!items.is_empty() && !random.one_in(5)).then(|| items[random.below(items.len())])
}

fn scroll_node(id: ScrollNodeId, parent: Option<ScrollNodeId>, offset: Vec2) -> ScrollNodeSnapshot {
    let empty = Rect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };
    ScrollNodeSnapshot {
        id,
        owner: id.0,
        parent,
        offset,
        configured_axis: ScrollAxisSnapshot::Both,
        viewport: empty,
        content_size: Size {
            width: 0.0,
            height: 0.0,
        },
        layout_content_bounds_at_zero: empty,
        scrollbar_overlay: ScrollbarOverlayWitness {
            vertical_track: None,
            vertical_thumb: None,
            horizontal_track: None,
            horizontal_thumb: None,
            interaction: ScrollbarInteractionWitness {
                hovered: false,
                dragging_axis: None,
                has_interaction_timestamp: false,
            },
            paint_state: ScrollbarPaintStateWitness::NotPaintable,
            sampled_alpha: 0.0,
            shadow_blur_radius: 0.0,
        },
        generation: 1,
    }
}

#[test]
fn random_property_graphs_resolve_to_the_reference() {
    for seed in 0..40 {
        let artifact = random_artifact(&mut Random(seed));
        let properties = ArtifactProperties::new(&artifact);
        assert_matches_reference(&format!("seed {seed}"), &artifact, &properties);
    }
}

/// What depends on one owner's layout position, found the slow way.
struct Dependants<'a> {
    artifact: &'a RecordedFrame,
    frames: FxHashSet<NodeKey>,
}

impl<'a> Dependants<'a> {
    fn new(artifact: &'a RecordedFrame, broken: NodeKey) -> Self {
        let mut frames = FxHashSet::from_iter([broken]);
        loop {
            let before = frames.len();
            for node in &artifact.layout_position_nodes {
                if let SpatialPositionReference::LayoutParent(Some(reference))
                | SpatialPositionReference::Anchor(reference) = node.reference
                    && frames.contains(&reference)
                {
                    frames.insert(node.owner);
                }
            }
            if frames.len() == before {
                return Self { artifact, frames };
            }
        }
    }

    fn has_snap(&self, owner: NodeKey) -> bool {
        let mut nodes = self.artifact.snap_nodes.iter();
        let (_, node) = nodes.find(|(snapped, _)| *snapped == owner).unwrap();
        let frame = node.frame.filter(|_| node.points != [None, None]);
        frame.is_some_and(|frame| self.frames.contains(&frame.0))
            || node.parent.is_some_and(|parent| self.has_snap(parent.0))
    }

    fn has_chunk(&self, chunk: &PaintChunk) -> bool {
        let frame = chunk.properties.layout_position;
        self.has_snap(chunk.owner)
            || chunk.frame == PaintChunkFrame::Layout
                && frame.is_some_and(|frame| self.frames.contains(&frame.0))
    }

    fn has_clip(&self, id: ClipNodeId) -> bool {
        let mut nodes = self.artifact.clip_nodes.iter();
        let node = nodes.find(|node| node.id == id).unwrap();
        node.geometry.is_owner_local() && self.frames.contains(&node.owner)
            || node.behavior == ClipBehavior::Intersect
                && node.parent.is_some_and(|parent| self.has_clip(parent))
    }
}

#[test]
fn a_broken_anchor_fails_only_what_depends_on_it() {
    // One more than the graphs use.
    let nowhere = keys(25)[24];
    let (mut failed, mut resolved) = (0, 0);
    for seed in 0..60 {
        let mut random = Random(seed);
        let healthy = random_artifact(&mut random);
        let mut broken = healthy.clone();
        let mut anchored: Vec<_> = broken
            .layout_position_nodes
            .iter_mut()
            .filter(|node| matches!(node.reference, SpatialPositionReference::Anchor(_)))
            .collect();
        if anchored.is_empty() {
            continue;
        }
        let node = anchored.swap_remove(random.below(anchored.len()));
        let error = match seed % 3 {
            0 => {
                node.reference = SpatialPositionReference::Anchor(nowhere);
                let missing = GroupId::LayoutPosition(LayoutPositionNodeId(nowhere));
                ResolveError::Missing(missing)
            }
            1 => {
                node.reference = SpatialPositionReference::Anchor(node.owner);
                ResolveError::Cyclic(GroupId::LayoutPosition(node.id))
            }
            _ => {
                node.reference_scroll = Some(ScrollNodeId(node.owner));
                ResolveError::InvalidLayoutReference(node.id)
            }
        };
        let owner = node.owner;
        let dependants = Dependants::new(&healthy, owner);

        let adapter = flat(&broken);
        let scene = adapter.scene();
        let healthy_properties = ArtifactProperties::new(&healthy);
        let broken_properties = ArtifactProperties::new(&broken);
        // Breaking a layout position leaves the snap chain itself the same.
        let mut before = Resolver::new(&healthy_properties, 1.25);
        let mut after = Resolver::new(&broken_properties, 1.25);
        let mut check = |label: String, depends: bool, same: bool, found: Option<ResolveError>| {
            if depends {
                assert_eq!(found, Some(error), "seed {seed}: {label}");
                failed += 1;
            } else {
                assert!(same, "seed {seed}: {label} changed: {found:?}");
                resolved += 1;
            }
        };
        // Twice, so that remembered failures are looked at too.
        for _ in 0..2 {
            for (chunk, segment) in broken.chunks.iter().zip(segments(scene)) {
                let groups = scene.groups(segment).unwrap();
                let found = after.placement(&groups);
                let same = found == before.placement(&groups);
                let depends = dependants.has_chunk(chunk);
                check(format!("{:?}", chunk.id), depends, same, found.err());
            }
            for clip in &broken.clip_nodes {
                let found = after.folded_clip(Some(clip.id));
                let same = found == before.folded_clip(Some(clip.id));
                let depends = dependants.has_clip(clip.id);
                check(format!("{:?}", clip.id), depends, same, found.err());
            }
            for transform in &broken.transform_nodes {
                let found = after.transform(transform.id);
                let same = found == before.transform(transform.id);
                let depends = dependants.frames.contains(&transform.owner);
                check(format!("{:?}", transform.id), depends, same, found.err());
            }
        }
    }
    assert!(failed > 0 && resolved > 0);
}
