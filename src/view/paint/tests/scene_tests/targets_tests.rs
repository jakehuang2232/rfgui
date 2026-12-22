//! Stages 2 and 3 on recordings.

use super::planner::{Plans, assert_same_targets, view};
use super::resolve_tests::{HOST_OFFSETS, INCOMING, SCALES, recordings};
use super::*;
use crate::style::{Angle, BorderRadius, Rotate, Scale, TransformOrigin};
use crate::view::compositor::property_tree::{ClipGeometry, TransformNodeId};
use crate::view::frame_graph::scene::isolate::{Decision, LayerGroup};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::targets::Entry;
use crate::view::paint::compiler::{
    ArtifactSurfaceCompositeGeometryStamp, RetainedSurfaceRasterRole,
};
use crate::view::paint::scene_adapter::artifact_properties::ArtifactProperties;
use crate::view::paint::tests::retained_acceptance_fixtures::{element, style};
use crate::view::viewport::Viewport;

const EXTENT: [f32; 2] = [420.0, 360.0];

/// Returns in how many surroundings there was something to compare with.
fn compare(label: &str, artifact: &PaintArtifact) -> usize {
    let mut compared = 0;
    for scale in SCALES {
        for host in HOST_OFFSETS {
            for incoming in [None, Some(INCOMING)] {
                let view = view(scale, host, incoming);
                compared += usize::from(assert_same_targets(label, artifact, view));
            }
        }
    }
    compared
}

/// Gives every chunk that draws nothing one invisible rectangle. The planner
/// makes room for such a chunk and keeps a target for its owner, while for
/// the scene there is nothing there.
fn with_something_everywhere(artifact: &mut PaintArtifact) {
    let mut ops = Vec::new();
    for chunk in artifact.chunks.iter_mut() {
        let start = ops.len();
        if chunk.op_range.is_empty() {
            let mut rect = rect_phase_op(0.0, [0.0; 4]);
            rect.params.position = [chunk.bounds.x, chunk.bounds.y];
            rect.params.size = [chunk.bounds.width, chunk.bounds.height];
            chunk.payload_identity = PaintPayloadIdentity::prepared_rects([&rect]).unwrap();
            ops.push(PaintOp::DrawRect(rect));
        } else {
            ops.extend(artifact.ops[chunk.op_range.clone()].iter().cloned());
        }
        chunk.op_range = start..ops.len();
    }
    artifact.ops = ops.into();
}

#[test]
fn recordings_without_scrolls_get_the_planners_targets() {
    let mut compared = 0;
    for (label, _, mut artifact) in recordings() {
        if artifact.scroll_nodes.is_empty() {
            with_something_everywhere(&mut artifact);
            compared += usize::from(compare(&label, &artifact) >= 24);
        }
    }
    assert!(compared >= 18, "{compared}");
}

/// What scrolls is not in a target of its own any more, so targets have other
/// sizes and places. Which groups have one does not change.
#[test]
fn recordings_with_scrolls_isolate_the_same_groups() {
    let mut compared = 0;
    for (label, _, mut artifact) in recordings() {
        if artifact.scroll_nodes.is_empty() {
            continue;
        }
        compared += 1;
        with_something_everywhere(&mut artifact);
        let plans = Plans::new(&label, &artifact, view(2.0, [0.0; 2], None)).unwrap();
        let old = plans.old.nodes().iter().map(|node| node.identity());
        let mut old: Vec<_> = old
            .filter(|identity| identity.role != RetainedSurfaceRasterRole::ScrollContent)
            .map(|identity| {
                let is_effect = identity.role == RetainedSurfaceRasterRole::PropertyEffect;
                (identity.boundary_root, is_effect)
            })
            .collect();
        let new = plans.isolation.sections.iter();
        let mut new: Vec<_> = new
            .filter(|section| section.decision != Decision::Direct)
            .map(|section| {
                let group = section.key.group;
                (group.owner(), matches!(group, LayerGroup::Effect(_)))
            })
            .collect();
        for groups in [&mut old, &mut new] {
            groups.sort();
            groups.dedup();
        }
        assert_eq!(old, new, "{label}");
    }
    assert!(compared > 0);
}

/// The outer shadow is clipped by the surroundings, the rest by the clip of
/// the element, which replaces them.
#[test]
fn a_chunk_with_two_clips_keeps_both() {
    let artifact = crate::view::paint::planning_tests::exact_self_clip_shadow_artifact();
    assert!(compare("shadow outside a self clip", &artifact) >= 18);
}

struct Tree {
    arena: NodeArena,
    root: NodeKey,
    next_id: u64,
}

impl Tree {
    fn new() -> Self {
        let mut arena = new_test_arena();
        let root = element(0xd3_0000, EXTENT, style(EXTENT, None, None));
        let root = commit_element(&mut arena, Box::new(root));
        Self {
            arena,
            root,
            next_id: 0xd3_0001,
        }
    }

    fn add(&mut self, parent: NodeKey, size: [f32; 2], style: Style) -> NodeKey {
        let child = element(self.next_id, size, style);
        self.next_id += 1;
        commit_child(&mut self.arena, parent, Box::new(child))
    }

    fn record(mut self) -> PaintArtifact {
        let (arena, root) = (&mut self.arena, self.root);
        crate::view::viewport::layout_artifact_style_scene_for_test(
            &mut Viewport::new(),
            arena,
            root,
            EXTENT,
        );
        let (properties, generations) = sync_identity(arena, &[root]);
        record_surface_dag_frame_artifact(arena, &[root], &properties, &generations)
    }
}

fn late(at: [f32; 2]) -> ParsedValue {
    let position = Position::absolute()
        .left(Length::px(at[0]))
        .top(Length::px(at[1]));
    ParsedValue::position(position.clip(ClipMode::Viewport))
}

/// Elements at fractional places with transforms, opacities, rounded corners
/// that mask what is inside, shadows, and content painted late.
fn random_tree(random: &mut Random) -> PaintArtifact {
    let mut tree = Tree::new();
    let mut parents = vec![tree.root];
    for _ in 0..9 {
        let parent = parents[random.below(parents.len())];
        let size = [0, 1].map(|_| 8.0 + random.below(1200) as f32 * 0.13);
        let at = [0, 1].map(|_| random.below(1500) as f32 * 0.17 - 40.0);
        let color = (!random.one_in(3)).then_some([200, 40, 90, 255]);
        let mut style = style(size, Some(at), color);
        if random.one_in(2) {
            let entry = match random.below(3) {
                0 => Translate::xy(Length::px(at[1] * 0.3), Length::px(at[0] * 0.21)),
                1 => Rotate::z(Angle::deg(random.below(360) as f32)),
                _ => Scale::xy(0.4 + random.below(20) as f32 * 0.11, 1.3),
            };
            style.set_transform(Transform::new([entry]));
            style.set_transform_origin(TransformOrigin::px(at[0] * 0.1, 3.0));
        }
        if random.one_in(3) {
            let opacity = Opacity::new(0.2 + random.below(6) as f32 * 0.1);
            style.insert(PropertyId::Opacity, ParsedValue::Opacity(opacity));
        }
        if random.one_in(4) {
            style.set_border_radius(BorderRadius::uniform(Length::px(5.0)));
        }
        if random.one_in(6) {
            let shadow = BoxShadow::new().offset_x(7.0).blur(3.0);
            style.set_box_shadow(vec![shadow.color(Color::rgb(0, 0, 255))]);
        }
        if random.one_in(6) {
            style.insert(PropertyId::Position, late(at));
        }
        parents.push(tree.add(parent, size, style));
    }
    let mut artifact = tree.record();
    with_something_everywhere(&mut artifact);
    if random.one_in(2) {
        let scissor = [30, 20, 200, 170];
        clip_contents(&mut artifact, parents[random.below(4)], scissor);
    }
    artifact
}

/// Clips everything inside `owner`, as a text area does.
fn clip_contents(artifact: &mut PaintArtifact, owner: NodeKey, scissor: [u32; 4]) {
    let parents: Vec<_> = artifact
        .owner_nodes
        .iter()
        .map(|n| (n.owner, n.parent))
        .collect();
    let above = |owner| parents.iter().find(|(other, _)| *other == owner)?.1;
    let is_inside =
        |inner| std::iter::successors(above(inner), |&at| above(at)).any(|at| at == owner);
    // A contents clip that clips nothing keeps an opacity from being drawn
    // directly in the planner only.
    if !artifact.chunks.iter().any(|chunk| is_inside(chunk.owner)) {
        return;
    }
    let states = &mut artifact.owner_property_states;
    let Some(state) = states.iter_mut().find(|state| state.owner == owner) else {
        return;
    };
    let outer = state.paint.clip;
    let id = ClipNodeId {
        owner,
        role: ClipNodeRole::ContentsClip,
    };
    let narrow = |clip: &mut Option<ClipNodeId>| {
        if *clip == outer {
            *clip = Some(id);
        }
    };
    narrow(&mut state.descendants.clip);
    for state in states.iter_mut().filter(|state| is_inside(state.owner)) {
        narrow(&mut state.paint.clip);
        narrow(&mut state.descendants.clip);
    }
    for chunk in artifact.chunks.iter_mut() {
        if is_inside(chunk.owner) {
            narrow(&mut chunk.properties.clip);
        }
    }
    for clip in &mut artifact.clip_nodes {
        let hangs_free = clip.parent.is_none() && clip.behavior == ClipBehavior::Replace;
        if is_inside(clip.owner) && !hangs_free {
            narrow(&mut clip.parent);
        }
    }
    artifact.clip_nodes.push(ClipNodeSnapshot {
        id,
        owner,
        parent: outer,
        geometry: ClipGeometry::Viewport(scissor),
        behavior: ClipBehavior::Intersect,
        generation: 1,
    });
}

/// Whether late content is in a group it does not escape from: nothing clips
/// the group, or the content is late inside of late content. The planner draws
/// all of such a group where it first appears. Now what is painted late stays
/// late.
fn paints_late_in_a_group(artifact: &PaintArtifact) -> bool {
    let clip = |id| artifact.clip_nodes.iter().find(|clip| clip.id == id);
    let above = |owner| {
        let mut owners = artifact.owner_nodes.iter();
        owners.find(|node| node.owner == owner)?.parent
    };
    let state = |owner| {
        let mut states = artifact.owner_property_states.iter();
        states.find(|state| state.owner == owner).unwrap().paint
    };
    artifact.chunks.iter().any(|chunk| {
        let leaf = chunk.properties.clip.and_then(clip);
        let mut chain = std::iter::successors(leaf, |node| node.parent.and_then(clip));
        let Some(replace) = chain.find(|node| node.behavior == ClipBehavior::Replace) else {
            return false;
        };
        std::iter::successors(above(replace.owner), |&at| above(at)).any(|owner| {
            let state = state(owner);
            let transforms = state.transform.is_some_and(|id| id.0 == owner);
            let fades = state.effect.is_some_and(|id| id.0 == owner);
            (transforms || fades) && (state.clip.is_none() || replace.parent.is_some())
        })
    })
}

#[test]
fn random_trees_get_the_planners_targets() {
    let mut compared = 0;
    for seed in 0..40 {
        let artifact = random_tree(&mut Random(seed));
        if !paints_late_in_a_group(&artifact) {
            compared += usize::from(compare(&format!("seed {seed}"), &artifact) > 0);
        }
    }
    assert!(compared >= 8, "{compared}");
}

/// The one case in which an opacity is drawn directly, and the ones next to
/// it: ending inside a pixel, with round corners, around a child.
#[test]
fn a_plain_fill_fades_directly_when_the_planner_does_it() {
    let red = Some([255, 0, 0, 255]);
    let faded = |size, at| {
        let mut style = style(size, Some(at), red);
        style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
        style
    };
    let mut tree = Tree::new();
    tree.add(tree.root, [40.0, 20.0], faded([40.0, 20.0], [20.0, 12.0]));
    // Whole pixels at 1 and 2 only.
    tree.add(tree.root, [41.0, 21.0], faded([41.0, 21.0], [80.0, 44.0]));
    let mut rounded = faded([40.0, 20.0], [160.0, 12.0]);
    rounded.set_border_radius(BorderRadius::uniform(Length::px(4.0)));
    tree.add(tree.root, [40.0, 20.0], rounded);
    let around = tree.add(tree.root, [40.0, 20.0], faded([40.0, 20.0], [240.0, 12.0]));
    let inner = style([10.0, 10.0], Some([4.0, 4.0]), red);
    tree.add(around, [10.0, 10.0], inner);
    let mut artifact = tree.record();
    with_something_everywhere(&mut artifact);
    assert!(compare("plain fills", &artifact) >= 18);
    for (scale, targets) in [(1.0, 2), (1.25, 3), (2.0, 2)] {
        let plans = Plans::new("plain fills", &artifact, view(scale, [0.0; 2], None)).unwrap();
        assert_eq!(plans.new.targets.len(), targets, "{scale}");
    }
}

/// One target needs a window, with another one inside it. The other needs
/// more pixels than a texture has, even for what is seen.
#[test]
fn large_groups_get_the_planners_windows() {
    let red = Some([255, 0, 0, 255]);
    let mut tree = Tree::new();
    let mut turned = style([6000.0, 5000.0], Some([-900.5, -700.25]), red);
    turned.set_transform(Transform::new([Rotate::z(Angle::deg(20.0))]));
    let turned = tree.add(tree.root, [6000.0, 5000.0], turned);
    let mut faded = style([5500.0, 4800.0], Some([30.25, 40.5]), red);
    faded.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let faded = tree.add(turned, [5500.0, 4800.0], faded);
    let inner = style([2000.0, 2000.0], Some([700.0, 600.0]), red);
    tree.add(faded, [2000.0, 2000.0], inner);
    let mut flat = style([400.0, 12000.0], Some([0.0, 0.0]), red);
    flat.set_transform(Transform::new([Scale::xy(1.0, 0.03)]));
    flat.set_transform_origin(TransformOrigin::px(0.0, 0.0));
    tree.add(tree.root, [400.0, 12000.0], flat);
    let mut artifact = tree.record();
    with_something_everywhere(&mut artifact);
    assert!(compare("large groups", &artifact) >= 18);
    let plans = Plans::new("large groups", &artifact, view(1.0, [0.0; 2], None)).unwrap();
    let rasters: Vec<_> = plans.new.targets.iter().map(|t| t.raster).collect();
    assert_eq!(rasters.len(), 3);
    let windows = rasters.iter().filter(|raster| raster.size[1] < 3000);
    assert_eq!(windows.count(), 2);
    assert!(rasters.iter().any(|raster| raster.scale < 1.0));
}

/// A clipped group, content of it that is painted late, and more of the group
/// between the two.
#[test]
fn late_content_of_a_clipped_group_composites_as_the_planner_does() {
    let mut tree = Tree::new();
    let red = Some([255, 0, 0, 255]);
    let outer = tree.add(
        tree.root,
        [200.0, 150.0],
        style([200.0, 150.0], Some([20.5, 10.0]), red),
    );
    let mut group = style([90.0, 80.0], Some([8.25, 9.0]), red);
    group.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
    let group = tree.add(outer, [90.0, 80.0], group);
    let mut fixed = style([300.0, 30.0], None, red);
    fixed.insert(PropertyId::Position, late([150.0, 20.0]));
    tree.add(group, [300.0, 30.0], fixed);
    tree.add(
        group,
        [40.0, 40.0],
        style([40.0, 40.0], Some([3.0, 4.0]), red),
    );
    tree.add(
        tree.root,
        [60.0, 60.0],
        style([60.0, 60.0], Some([200.0, 20.0]), red),
    );
    let mut artifact = tree.record();
    with_something_everywhere(&mut artifact);
    clip_contents(&mut artifact, outer, [20, 10, 100, 90]);
    assert!(compare("late content", &artifact) >= 18);
    let plans = Plans::new("late content", &artifact, view(1.0, [0.0; 2], None)).unwrap();
    let escapes = plans
        .isolation
        .sections
        .iter()
        .map(|s| s.key.escape.is_some());
    assert_eq!(escapes.collect::<Vec<_>>(), [false, true]);
}

/// An element that only moves another one, and does not even have an empty
/// chunk. The planner folds it, but leaves its translation to the matrix of a
/// transform inside, which does not contain it.
#[test]
fn the_planner_loses_a_translation_around_another_transform() {
    let plans = |inner: fn(&mut Style)| {
        let mut tree = Tree::new();
        let mut shell = style([100.0, 80.0], Some([20.0, 10.0]), None);
        let shift = Translate::xy(Length::px(40.0), Length::px(24.0));
        shell.set_transform(Transform::new([shift]));
        let shell = tree.add(tree.root, [100.0, 80.0], shell);
        let mut style = style([30.0, 20.0], Some([5.5, 6.25]), Some([255, 0, 0, 255]));
        inner(&mut style);
        tree.add(shell, [30.0, 20.0], style);
        let mut artifact = tree.record();
        with_something_everywhere(&mut artifact);
        let chunks = artifact.chunks.iter().filter(|chunk| chunk.owner != shell);
        artifact.chunks = chunks.cloned().collect();
        renumber(&mut artifact);
        let adapter = resolve_tests::adapted(&artifact);
        let properties = ArtifactProperties::new(&artifact);
        let mut resolver = Resolver::new(&properties, adapter.scene().snap_chain(), 1.0);
        let moved = resolver
            .transform(TransformNodeId(shell))
            .unwrap()
            .matrix
            .w_axis;
        let plans = Plans::new("shell", &artifact, view(1.0, [0.0; 2], None)).unwrap();
        let [node] = plans.old.nodes() else {
            panic!("the planner folds the shell");
        };
        let (ArtifactSurfaceCompositeGeometryStamp::Transform {
            destination_bounds_bits: old,
            ..
        }
        | ArtifactSurfaceCompositeGeometryStamp::Effect {
            destination_bounds_bits: old,
            ..
        }
        | ArtifactSurfaceCompositeGeometryStamp::ScrollContent {
            destination_bounds_bits: old,
            ..
        }) = node.geometry();
        let new = plans.new.root.iter().find_map(|entry| match entry {
            Entry::Composite(composite) => Some(composite.destination),
            _ => None,
        });
        ([moved.x, moved.y], old.map(f32::from_bits), new.unwrap())
    };
    let (_, old, new) = plans(|style| {
        style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
        style.set_border_radius(BorderRadius::uniform(Length::px(5.0)));
    });
    assert_eq!(new, old);
    let (moved, [x, y, width, height], new) = plans(|style| {
        style.set_transform(Transform::new([Rotate::z(Angle::deg(30.0))]));
    });
    assert!(moved[0] != 0.0 && moved[1] != 0.0);
    assert_eq!(new, [x + moved[0], y + moved[1], width, height]);
}

/// Makes the commands consecutive again after chunks were taken out.
fn renumber(artifact: &mut PaintArtifact) {
    let mut ops = Vec::new();
    for chunk in artifact.chunks.iter_mut() {
        let start = ops.len();
        ops.extend(artifact.ops[chunk.op_range.clone()].iter().cloned());
        chunk.op_range = start..ops.len();
    }
    artifact.ops = ops.into();
}
