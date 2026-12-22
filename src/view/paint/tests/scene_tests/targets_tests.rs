//! Isolation and targets on recordings.

use super::frames::PlannedScene;
use super::resolve_tests::INCOMING;
use super::*;
use crate::style::{Angle, BorderRadius, Rotate, Scale, TransformOrigin};
use crate::view::compositor::property_tree::ClipGeometry;
use crate::view::frame_graph::scene::targets::{Entry, Targets};
use crate::view::paint::tests::retained_acceptance_fixtures::{element, style};
use crate::view::viewport::Viewport;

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

    fn record(mut self) -> RecordedFrame {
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
pub(in crate::view::paint::tests) fn random_tree(random: &mut Random) -> RecordedFrame {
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
    if random.one_in(2) {
        let scissor = [30, 20, 200, 170];
        clip_contents(&mut artifact, parents[random.below(4)], scissor);
    }
    artifact
}

/// Clips everything inside `owner`, as a text area does.
fn clip_contents(artifact: &mut RecordedFrame, owner: NodeKey, scissor: [u32; 4]) {
    let parents: Vec<_> = artifact
        .owner_nodes
        .iter()
        .map(|n| (n.owner, n.parent))
        .collect();
    let above = |owner| parents.iter().find(|(other, _)| *other == owner)?.1;
    let is_inside =
        |inner| std::iter::successors(above(inner), |&at| above(at)).any(|at| at == owner);
    // An element without contents has no such clip.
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
        mask_scope: None,
        generation: 1,
    });
}

/// What the root target and the others draw at `view`.
fn planned(artifact: &RecordedFrame, view: &View) -> Targets {
    PlannedScene::default().update(artifact, view).1.clone()
}

/// The outer shadow is clipped by the surroundings, the rest by the clip of
/// the element, which replaces them.
#[test]
fn a_chunk_with_two_clips_keeps_both() {
    let artifact = exact_self_clip_shadow_artifact();
    let scissors = |incoming| {
        let targets = planned(&artifact, &view(2.0, [0.0; 2], incoming));
        assert_eq!(targets.targets, []);
        let scissors = targets.root.iter().map(|entry| match entry {
            Entry::Draw(draw) => draw.state.scissor,
            other => panic!("only commands of its own: {other:?}"),
        });
        scissors.collect::<Vec<_>>()
    };
    // All of the anchor, for the fill and the border.
    let own = Some([0, 0, 640, 480]);
    assert_eq!(scissors(None), [None, own, own]);
    let incoming = INCOMING.map(|edge| edge * 2);
    assert_eq!(scissors(Some(INCOMING)), [Some(incoming), own, own]);
}

/// The one case in which an opacity is drawn directly, and the ones next to
/// it: ending inside a pixel, with round corners, around a child.
#[test]
fn only_a_plain_fill_on_whole_pixels_fades_directly() {
    let red = Some([255, 0, 0, 255]);
    let faded = |size, at| {
        let mut style = style(size, Some(at), red);
        style.insert(PropertyId::Opacity, ParsedValue::Opacity(Opacity::new(0.5)));
        style
    };
    let mut tree = Tree::new();
    let on_pixels = tree.add(tree.root, [40.0, 20.0], faded([40.0, 20.0], [20.0, 12.0]));
    // Whole pixels at 1 and 2 only.
    let odd = tree.add(tree.root, [41.0, 21.0], faded([41.0, 21.0], [80.0, 44.0]));
    let mut round = faded([40.0, 20.0], [160.0, 12.0]);
    round.set_border_radius(BorderRadius::uniform(Length::px(4.0)));
    let round = tree.add(tree.root, [40.0, 20.0], round);
    let around = tree.add(tree.root, [40.0, 20.0], faded([40.0, 20.0], [240.0, 12.0]));
    let inner = style([10.0, 10.0], Some([4.0, 4.0]), red);
    tree.add(around, [10.0, 10.0], inner);
    let artifact = tree.record();
    for (scale, odd_is_direct) in [(1.0, true), (1.25, false), (2.0, true)] {
        let targets = planned(&artifact, &view(scale, [0.0; 2], None));
        let isolated = |owner| {
            let mut targets = targets.targets.iter();
            targets.any(|target| target.key.group.owner() == owner)
        };
        assert_eq!(
            [on_pixels, odd, round, around].map(isolated),
            [false, !odd_is_direct, true, true],
            "{scale}"
        );
    }
}
