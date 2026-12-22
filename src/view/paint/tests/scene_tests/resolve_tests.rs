//! The resolver against the compiler it takes over from, bit for bit.

use glam::{Mat4, Vec2};
use rustc_hash::FxHashSet;

use super::*;
use crate::view::base_component::{
    ScrollAxisSnapshot, ScrollbarInteractionWitness, ScrollbarOverlayWitness,
    ScrollbarPaintStateWitness, Size,
};
use crate::view::compositor::property_tree::{
    ClipGeometry, LayoutPositionNodeId, LayoutPositionNodeSnapshot, ScrollNodeId,
    ScrollNodeSnapshot, SpatialPositionReference, TransformNodeId, TransformNodeSnapshot,
    VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::groups::{GroupId, SnapNodeId};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::error::ResolveError;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::paint::compiler::{
    ArtifactSurfaceHostPlacementProjection, ChunkTranslation, place_artifact_chunks,
};
use crate::view::paint::scene_adapter::artifact_properties::ArtifactProperties;
use crate::view::paint::tests::retained_acceptance_fixtures::Scene as Recorded;
use crate::view::paint::tests::translation_invariance_tests::hosted;

pub(super) const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
pub(in crate::view::paint::tests) const HOST_OFFSETS: [[f32; 2]; 3] =
    [[0.0, 0.0], [12.0, -5.0], [0.3, 7.45]];
pub(in crate::view::paint::tests) const INCOMING: [u32; 4] = [4, 6, 60, 40];

pub(super) fn adapted(artifact: &PaintArtifact) -> SceneAdapter {
    let mut adapter = SceneAdapter::default();
    assert_eq!(adapter.update(artifact).problems, []);
    adapter
}

fn matrix_bits(matrix: Mat4) -> [u32; 16] {
    matrix.to_cols_array().map(f32::to_bits)
}

fn point_bits(point: [f32; 2]) -> [u32; 2] {
    point.map(f32::to_bits)
}

fn assert_matches_compiler(
    label: &str,
    artifact: &PaintArtifact,
    properties: &impl PropertySource,
) {
    let adapter = adapted(artifact);
    let scene = adapter.scene();
    let segments = segments(scene);
    let spatial = ArtifactSpatialProjection::try_new(artifact).unwrap();
    let mut clips = artifact.clip_nodes.clone();
    spatial.place_clips(&mut clips).unwrap();
    for scale in SCALES {
        let label = format!("{label} at {scale}");
        let mut resolver = Resolver::new(properties, scene.snap_chain(), scale);
        let placements = place_artifact_chunks(artifact, &spatial, scale).unwrap();
        for (index, &segment) in segments.iter().enumerate() {
            // Only a frame of one chunk splits it.
            let chunk = if artifact.chunks.len() == 1 { 0 } else { index };
            let placed = resolver.placement(&scene.groups(segment).unwrap()).unwrap();
            assert_eq!(
                ChunkTranslation::for_test(placed.origin, placed.snap, [0.0, 0.0]),
                placements.get(chunk).unwrap().in_span([0.0, 0.0]),
                "{label}: chunk {chunk}"
            );
        }
        let leaves = artifact.clip_nodes.iter().map(|clip| Some(clip.id));
        for leaf in leaves.chain([None]) {
            let folded = resolver.folded_clip(leaf).unwrap();
            for incoming in [None, Some(INCOMING)] {
                let expected =
                    resolve_artifact_surface_clip_for_test(leaf, &clips, incoming).unwrap();
                let expected = match expected {
                    ResolvedClip::Unclipped => ClipArea::Unclipped,
                    ResolvedClip::Scissor(scissor) => ClipArea::Scissor(scissor),
                    ResolvedClip::Empty => ClipArea::Empty,
                };
                let area = folded.within(incoming);
                assert_eq!(area, expected, "{label}: {leaf:?} in {incoming:?}");
            }
        }
        for transform in &artifact.transform_nodes {
            assert_eq!(
                matrix_bits(resolver.transform(transform.id).unwrap().matrix),
                matrix_bits(spatial.owner_viewport_transform(transform.id).unwrap()),
                "{label}: {:?}",
                transform.id
            );
        }
        let host_placement = ArtifactSurfaceHostPlacementProjection::new(&spatial);
        for host in HOST_OFFSETS {
            let expected = host_placement.resolve(host, scale).unwrap();
            for node in &artifact.owner_nodes {
                let delta = resolver.host_delta(Some(SnapNodeId(node.owner)), host);
                assert_eq!(
                    point_bits(delta.unwrap()),
                    point_bits(expected.owner_paint_offset(node.owner).unwrap()),
                    "{label}: {:?} in a host at {host:?}",
                    node.owner
                );
            }
        }
    }
}

/// Recordings with nested scrolls, anchors, transforms, self clips and
/// contents clips, at whole and fractional positions.
pub(in crate::view::paint::tests) fn recordings() -> Vec<(String, PropertyTrees, PaintArtifact)> {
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
fn recordings_resolve_as_the_compiler_places_them() {
    for (label, trees, mut artifact) in recordings() {
        // The live trees and the recorded copy hold the same nodes.
        assert_matches_compiler(&label, &artifact, &trees);
        assert_matches_compiler(&label, &artifact, &ArtifactProperties::new(&artifact));
        // As in the middle of layout transitions.
        for (index, node) in artifact.visual_offset_nodes.iter_mut().enumerate() {
            node.offset += Vec2::new(0.3, -1.7) * (index + 1) as f32;
        }
        let label = format!("{label}, moving");
        assert_matches_compiler(&label, &artifact, &ArtifactProperties::new(&artifact));
    }
}

/// An artifact with every kind of property node, referring to each other at
/// random but never in a circle. It draws nothing.
fn random_artifact(random: &mut Random) -> PaintArtifact {
    let owners = keys(24);
    let mut artifact = PaintArtifact::default();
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
        let mut point = || (!random.one_in(3)).then(|| point_bits(random.point()));
        let points_bits = [point(), point()];
        artifact.owner_nodes.push(PaintOwnerSnapshot {
            owner,
            parent,
            snap: PaintOwnerSnap {
                frame: earlier(random).map(LayoutPositionNodeId),
                points_bits,
            },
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
                composite_revision: 1,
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
fn random_property_graphs_resolve_as_the_compiler_places_them() {
    for seed in 0..40 {
        let artifact = random_artifact(&mut Random(seed));
        let properties = ArtifactProperties::new(&artifact);
        assert_matches_compiler(&format!("seed {seed}"), &artifact, &properties);
    }
}

/// What depends on one owner's layout position, found the slow way.
struct Dependants<'a> {
    artifact: &'a PaintArtifact,
    frames: FxHashSet<NodeKey>,
}

impl<'a> Dependants<'a> {
    fn new(artifact: &'a PaintArtifact, broken: NodeKey) -> Self {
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
        let mut nodes = self.artifact.owner_nodes.iter();
        let node = nodes.find(|node| node.owner == owner).unwrap();
        let frame = node
            .snap
            .frame
            .filter(|_| node.snap.points_bits != [None, None]);
        frame.is_some_and(|frame| self.frames.contains(&frame.0))
            || node.parent.is_some_and(|parent| self.has_snap(parent))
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

        let adapter = adapted(&broken);
        let scene = adapter.scene();
        let healthy_properties = ArtifactProperties::new(&healthy);
        let broken_properties = ArtifactProperties::new(&broken);
        // Breaking a layout position leaves the snap chain itself the same.
        let mut before = Resolver::new(&healthy_properties, scene.snap_chain(), 1.25);
        let mut after = Resolver::new(&broken_properties, scene.snap_chain(), 1.25);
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
