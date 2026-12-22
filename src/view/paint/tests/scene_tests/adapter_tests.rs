use super::*;
use crate::view::compositor::property_tree::ScrollNodeId;
use crate::view::frame_graph::scene::delta::SceneDelta;
use crate::view::frame_graph::scene::groups::GroupRefs;
use crate::view::render_pass::shadow_module::{ShadowParams, ShadowShape};

#[derive(Clone, Debug)]
struct Chunk {
    slot: u16,
    /// One rectangle for each.
    colors: Vec<f32>,
    scroll: Option<ScrollNodeId>,
}

fn chunk(slot: u16) -> Chunk {
    Chunk {
        slot,
        colors: vec![0.25, 0.5],
        scroll: None,
    }
}

fn artifact(owner: NodeKey, chunks: &[Chunk]) -> PaintArtifact {
    let mut artifact = PaintArtifact {
        owner_nodes: vec![PaintOwnerSnapshot {
            owner,
            parent: None,
            snap: PaintOwnerSnap::INHERIT,
        }],
        ..PaintArtifact::default()
    };
    for chunk in chunks {
        let rects = chunk.colors.iter().enumerate();
        let rects: Vec<_> = rects
            .map(|(index, &color)| rect_phase_op(index as f32, [color, 0.0, 0.0, 1.0]))
            .collect();
        let start = artifact.ops.len();
        let payload_identity = PaintPayloadIdentity::prepared_rects(&rects).unwrap();
        artifact
            .ops
            .extend(rects.into_iter().map(PaintOp::DrawRect));
        artifact.chunks.push(PaintChunk {
            id: PaintChunkId {
                owner,
                scope: PaintPropertyScope::SelfPaint,
                phase: PaintNodePhase::BeforeChildren,
                slot: chunk.slot,
                role: PaintChunkRole::SelfDecoration,
            },
            owner,
            op_range: start..artifact.ops.len(),
            frame: PaintChunkFrame::Viewport,
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 50.0,
            },
            properties: PropertyTreeState {
                scroll: chunk.scroll,
                ..PropertyTreeState::default()
            },
            content_revision: PaintContentRevision {
                self_paint_revision: 1,
                composite_revision: 1,
                topology_revision: 1,
            },
            payload_identity,
        });
    }
    artifact
}

/// Everything the scene says but its ids and content versions, in paint
/// order.
fn contents(scene: &Scene<PaintOp>) -> Vec<(GroupRefs, Vec<String>)> {
    let mut segments = Vec::new();
    for item in scene.paint_order() {
        match item {
            OrderItem::Segment(id) => segments.push((scene.groups(id).unwrap(), Vec::new())),
            OrderItem::Command(id) => {
                let command = scene.command(id).unwrap();
                let (_, commands) = segments.last_mut().expect("commands are in segments");
                commands.push(format!("{:?} {:?}", command.traits, command.params));
            }
        }
    }
    segments
}

/// Updates the scene and checks it against one made from scratch.
fn update(adapter: &mut SceneAdapter, artifact: &PaintArtifact) -> Vec<SceneDelta> {
    let update = adapter.update(artifact);
    let mut fresh = SceneAdapter::default();
    assert_eq!(update.problems, fresh.update(artifact).problems);
    assert_eq!(contents(adapter.scene()), contents(fresh.scene()));
    update.deltas
}

#[test]
fn an_updated_scene_equals_a_new_one() {
    let owner = keys(1)[0];
    for seed in 0..20 {
        let mut random = Random(seed);
        let mut chunks: Vec<_> = (0..6).map(chunk).collect();
        let mut next_slot = 6;
        let mut adapter = SceneAdapter::default();
        for _ in 0..40 {
            for _ in 0..random.below(4) {
                if chunks.is_empty() || random.one_in(4) {
                    chunks.insert(random.below(chunks.len() + 1), chunk(next_slot));
                    next_slot += 1;
                    continue;
                }
                let index = random.below(chunks.len());
                match random.below(5) {
                    0 => {
                        chunks.remove(index);
                    }
                    1 => {
                        let moved = chunks.remove(index);
                        chunks.insert(random.below(chunks.len() + 1), moved);
                    }
                    2 => {
                        let scroll = ScrollNodeId(owner);
                        chunks[index].scroll = random.one_in(2).then_some(scroll);
                    }
                    3 => {
                        let color = random.below(100) as f32 / 100.0;
                        chunks[index].colors.fill(color);
                    }
                    _ => chunks[index].colors.resize(random.below(4), 0.75),
                }
            }
            let artifact = artifact(owner, &chunks);
            update(&mut adapter, &artifact);
            assert_eq!(update(&mut adapter, &artifact), [], "nothing changed");
        }
    }
}

#[test]
fn content_groups_and_order_change_separately() {
    let owner = keys(1)[0];
    let mut chunks: Vec<_> = (0..4).map(chunk).collect();
    let mut adapter = SceneAdapter::default();
    update(&mut adapter, &artifact(owner, &chunks));
    let ids = segments(adapter.scene());

    chunks[1].colors[0] = 0.75;
    let deltas = update(&mut adapter, &artifact(owner, &chunks));
    // Both commands of the chunk: the comparison is by chunk.
    assert!(
        matches!(
            deltas[..],
            [
                SceneDelta::UpdateContent { .. },
                SceneDelta::UpdateContent { .. }
            ]
        ),
        "{deltas:?}"
    );

    chunks[2].scroll = Some(ScrollNodeId(owner));
    let deltas = update(&mut adapter, &artifact(owner, &chunks));
    assert!(
        matches!(deltas[..], [SceneDelta::Regroup { segment, .. }] if segment == ids[2]),
        "{deltas:?}"
    );

    chunks.swap(0, 3);
    let deltas = update(&mut adapter, &artifact(owner, &chunks));
    assert!(!deltas.is_empty());
    assert!(
        deltas
            .iter()
            .all(|delta| matches!(delta, SceneDelta::Move { .. })),
        "{deltas:?}"
    );

    // The others keep their place when one leaves or joins between them.
    let removed = chunks.remove(1);
    let deltas = update(&mut adapter, &artifact(owner, &chunks));
    assert_eq!(deltas, [SceneDelta::RemoveSegment { segment: ids[1] }]);
    chunks.insert(1, removed);
    let deltas = update(&mut adapter, &artifact(owner, &chunks));
    assert!(
        matches!(
            deltas[..],
            [
                SceneDelta::InsertSegment { .. },
                SceneDelta::InsertCommand { .. },
                SceneDelta::InsertCommand { .. }
            ]
        ),
        "{deltas:?}"
    );
}

#[test]
fn outer_shadows_get_their_own_segment_only_where_they_escape_the_self_clip() {
    let (arena, roots) = anchor_parent_self_clip_shadow_root();
    let (properties, generations) = sync_identity(&arena, &roots);
    let alone = record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations);
    let self_clip = alone.chunks[0].properties.clip;
    assert!(self_clip.is_some());
    // The compiler only tells the shadow apart in a frame of one chunk.
    let mut accompanied = alone.clone();
    let mut second = alone.chunks[0].clone();
    second.id.slot += 1;
    accompanied.chunks.push(second);

    let mut adapter = SceneAdapter::default();
    let mut rest = None;
    for _ in 0..2 {
        update(&mut adapter, &alone);
        let split = contents(adapter.scene());
        let clips: Vec<_> = split.iter().map(|(groups, _)| groups.clip).collect();
        assert_eq!(clips, [None, self_clip]);
        assert_eq!(split[0].1.len(), 1);
        assert_eq!(split[0].1.len() + split[1].1.len(), alone.ops.len());
        let rest = *rest.get_or_insert(segments(adapter.scene())[1]);
        assert_eq!(segments(adapter.scene())[1], rest);

        update(&mut adapter, &accompanied);
        let whole = contents(adapter.scene());
        assert_eq!(whole.len(), 2);
        assert!(
            whole
                .iter()
                .all(|(groups, ops)| groups.clip == self_clip && ops.len() == alone.ops.len())
        );
        assert_eq!(segments(adapter.scene())[0], rest);
    }
}

#[test]
fn malformed_parts_are_left_out_alone() {
    let owner = keys(1)[0];
    let healthy = artifact(owner, &[chunk(0), chunk(1), chunk(2)]);
    let mut adapter = SceneAdapter::default();
    update(&mut adapter, &healthy);
    let whole = contents(adapter.scene());
    let ids: Vec<_> = healthy.chunks.iter().map(|chunk| chunk.id).collect();
    let mut check = |broken: &PaintArtifact, problem, expected: Vec<_>| {
        // An unchanged artifact is just as broken in the next frame.
        for _ in 0..2 {
            assert_eq!(adapter.update(broken).problems, [problem]);
            assert_eq!(contents(adapter.scene()), expected);
        }
        update(&mut adapter, &healthy);
    };

    let without_second = vec![whole[0].clone(), whole[2].clone()];
    let mut broken = healthy.clone();
    broken.chunks[1].op_range.end = broken.ops.len() + 1;
    let problem = AdapterProblem::CommandRange(ids[1]);
    check(&broken, problem, without_second.clone());

    let mut broken = healthy.clone();
    broken.chunks[1].id = ids[0];
    let problem = AdapterProblem::DuplicateChunk(ids[0]);
    check(&broken, problem, without_second);

    let shape = ShadowShape::rounded_rect(0.0, 0.0, 5.0, 5.0, 0.0);
    let mut shadow = PreparedShadowOp::new(shape, ShadowParams::default()).unwrap();
    shadow.params.color[0] = f32::NAN;
    let mut broken = healthy.clone();
    broken.ops[2] = PaintOp::PreparedShadow(shadow);
    broken.chunks[1].content_revision.self_paint_revision += 1;
    let problem = AdapterProblem::Command {
        chunk: ids[1],
        index: 0,
        error: ArtifactSurfaceLocalizationError::InvalidLocalizedOp(
            ArtifactSurfacePaintOpKind::Shadow,
        ),
    };
    let mut expected = whole.clone();
    expected[1].1.remove(0);
    check(&broken, problem, expected);

    let mut broken = healthy.clone();
    broken.owner_nodes.push(broken.owner_nodes[0]);
    check(&broken, AdapterProblem::DuplicateOwner(owner), whole);
}
