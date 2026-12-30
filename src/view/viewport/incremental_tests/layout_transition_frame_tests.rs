//! Layout transitions frame by frame: a position sample is placed in the
//! frame that takes it, and a size transition settles on a fractional size.
//! An opacity transition keeps its group until it is over.

use super::super::Viewport;
use crate::style::{
    Animation, Animator, Keyframe, Layout, Length, Opacity, ParsedValue, Position, PropertyId,
    ScrollDirection, Style, Transition, TransitionProperty,
};
use crate::ui::{RsxNode, rsx};
use crate::view::base_component::DirtyFlags;
use crate::view::compositor::property_tree::{EffectNodeId, ScrollNodeId};
use crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty;
use crate::view::{Element as HostElement, Text as HostText};

/// A scrolling box around tall content, whose absolute child moves to
/// `left` with a transition, as a slider thumb does.
fn scene(left: f32) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(300.0),
            height: Length::px(200.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>
            <HostElement style={{ width: Length::px(300.0), height: Length::px(400.0) }}>
                <HostElement style={{
                    position: Position::absolute().left(Length::px(left)).top(Length::Zero),
                    width: Length::px(20.0),
                    height: Length::px(20.0),
                    transition: [Transition::new(TransitionProperty::Position, 1000).linear()],
                }} />
            </HostElement>
        </HostElement>
    }
}

/// One frame in the production order: layout, transition samples, the
/// relayout they ask for, then the property sync. Returns whether a
/// transition still runs.
fn frame(viewport: &mut Viewport, scene: &RsxNode, dt: f32, now: f64) -> bool {
    viewport.render_rsx(scene).expect("render");
    viewport.run_layout_pass();
    let transitions = viewport.run_post_layout_transitions(dt, now);
    if transitions.relayout_required {
        viewport.run_layout_pass();
    }
    viewport.sync_compositor_property_trees();
    transitions.redraw_changed
}

/// The frame's property trees see the element where it is drawn, so a
/// scroll container around it keeps its scroll geometry.
#[test]
fn a_position_transition_sample_is_placed_before_the_property_sync() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 200);
    viewport.set_use_incremental_commit(true);
    frame(&mut viewport, &scene(0.0), 0.0, 0.0);
    frame(&mut viewport, &scene(100.0), 0.0, 0.0);
    frame(&mut viewport, &scene(100.0), 0.5, 0.5);

    let scroller = viewport.scene.ui_root_keys[0];
    let arena = &viewport.scene.node_arena;
    let thumb = arena.children_of(arena.children_of(scroller)[0])[0];
    let x = arena
        .get(thumb)
        .expect("thumb")
        .element
        .box_model_snapshot()
        .x;
    assert!((x - 50.0).abs() < 0.01, "halfway from 0 to 100: {x}");
    let trees = &viewport.compositor.property_trees;
    assert!(
        trees.validation_errors.is_empty(),
        "{:?}",
        trees.validation_errors
    );
    assert!(trees.scroll_snapshot_for(ScrollNodeId(scroller)).is_some());
}

/// A box as tall as its child, whose own height transitions.
fn sized_by_child(width: f32, height: f32) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(300.0),
            layout: Layout::flow().column().no_wrap(),
            transition: [Transition::new(TransitionProperty::Height, 100).linear()],
        }}>
            <HostElement style={{ width: Length::px(width), height: Length::px(height) }} />
        </HostElement>
    }
}

/// Samples land on whole pixels; the track still ends, the box then takes
/// its exact content height, and laying it out again at that height starts
/// nothing.
#[test]
fn a_height_transition_to_a_fractional_height_settles() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 200);
    viewport.set_use_incremental_commit(true);
    frame(&mut viewport, &sized_by_child(300.0, 20.5), 0.0, 0.0);
    let mut running = Vec::new();
    for step in 1..=10 {
        let now = f64::from(step) * 0.05;
        running.push(frame(
            &mut viewport,
            &sized_by_child(300.0, 40.5),
            0.05,
            now,
        ));
    }
    assert!(
        !running[4..].iter().any(|&r| r),
        "the 100ms transition still runs 250ms later: {running:?}"
    );
    let root = viewport.scene.ui_root_keys[0];
    let snapshot = viewport
        .scene
        .node_arena
        .get(root)
        .expect("root")
        .element
        .box_model_snapshot();
    assert_eq!(snapshot.height, 40.5);

    let relaid = (11..=14)
        .map(|step| {
            frame(
                &mut viewport,
                &sized_by_child(280.0, 40.5),
                0.05,
                f64::from(step) * 0.05,
            )
        })
        .collect::<Vec<_>>();
    assert!(!relaid.iter().any(|&r| r), "a new transition: {relaid:?}");
}

/// A box that may fade, around another one.
fn fading(opacity: f32, transition: Vec<Transition>, animator: Option<Animator>) -> RsxNode {
    rsx! {
        <HostElement style={{
            width: Length::px(40.0),
            height: Length::px(40.0),
            opacity: Opacity::new(opacity),
            transition: transition,
            animator: animator,
        }}>
            <HostElement style={{ width: Length::px(20.0), height: Length::px(20.0) }} />
        </HostElement>
    }
}

/// The opacity of the group the root is, if it is one.
fn group_opacity(viewport: &Viewport) -> Option<f32> {
    let id = EffectNodeId(viewport.scene.ui_root_keys[0]);
    let effects = &viewport.compositor.property_trees.effects;
    effects.get(&id).map(|node| node.opacity)
}

/// Whether the opacity passes 1 or stays there, the group is only made and
/// removed once.
#[test]
fn a_group_lasts_as_long_as_its_opacity_animates() {
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 200);
    viewport.set_use_incremental_commit(true);
    let transition = || vec![Transition::new(TransitionProperty::Opacity, 1000).linear()];
    let [opaque, faded] = [1.0, 0.5].map(|opacity| fading(opacity, transition(), None));
    let at = |viewport: &mut Viewport, scene: &RsxNode, now| {
        frame(viewport, scene, 0.0, now);
        group_opacity(viewport)
    };
    assert_eq!(at(&mut viewport, &opaque, 0.0), None);
    assert_eq!(at(&mut viewport, &faded, 0.0), Some(1.0));
    assert_eq!(at(&mut viewport, &faded, 0.5), Some(0.75));
    assert_eq!(at(&mut viewport, &faded, 1.0), Some(0.5));
    assert_eq!(at(&mut viewport, &opaque, 2.0), Some(0.5));
    assert_eq!(at(&mut viewport, &opaque, 3.0), None);

    let keyframe = |progress, opacity| {
        let mut style = Style::new();
        style.insert(
            PropertyId::Opacity,
            ParsedValue::Opacity(Opacity::new(opacity)),
        );
        Keyframe::new(progress, style)
    };
    let keyframes = [(0.0, 0.5), (0.25, 1.0), (0.75, 1.0), (1.0, 0.5)];
    let animation = Animation::new(keyframes.map(|(at, opacity)| keyframe(at, opacity)));
    let animator = Animator::new([animation.duration(1000).linear()]);
    let animated = fading(1.0, Vec::new(), Some(animator));
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 200);
    viewport.set_use_incremental_commit(true);
    assert_eq!(at(&mut viewport, &animated, 0.0), Some(0.5));
    assert_eq!(at(&mut viewport, &animated, 0.25), Some(1.0));
    assert_eq!(at(&mut viewport, &animated, 0.5), Some(1.0));
    assert_eq!(at(&mut viewport, &animated, 1.5), None);
}

/// While an opacity is on its way, a frame only writes the value into the
/// effect node: neither the box nor the text mutates, so what was recorded
/// of them stays. Waiting out the delay changes nothing at all.
#[test]
fn a_running_fade_does_not_mutate_what_fades() {
    let scene = |opacity: f32| {
        let transition = || {
            [Transition::new(TransitionProperty::Opacity, 1000)
                .linear()
                .delay(1000)]
        };
        rsx! {
            <HostElement style={{
                width: Length::px(80.0),
                height: Length::px(40.0),
                opacity: Opacity::new(opacity),
                transition: transition(),
            }}>
                <HostText style={{
                    opacity: Opacity::new(opacity),
                    transition: transition(),
                }}>"fades"</HostText>
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 200);
    viewport.set_use_incremental_commit(true);
    let mut at = |opacity: f32, now: f64| {
        frame(&mut viewport, &scene(opacity), 0.0, now);
        let root = viewport.scene.ui_root_keys[0];
        clear_subtree_dirty_flags_with_arena_dirty(
            &mut viewport.scene.node_arena,
            root,
            DirtyFlags::ALL,
        );
        let arena = &viewport.scene.node_arena;
        let effects = &viewport.compositor.property_trees.effects;
        [root, arena.children_of(root)[0]].map(|key| {
            let effect = effects.get(&EffectNodeId(key)).map(|node| node.opacity);
            (effect, arena.mutation_revision(key))
        })
    };
    at(1.0, 0.0);
    at(0.5, 0.0);
    let waiting = at(0.5, 0.25);
    assert_eq!(waiting.map(|(opacity, _)| opacity), [Some(1.0); 2]);
    assert_eq!(at(0.5, 0.75), waiting);
    for (now, opacity) in [(1.25, 0.875), (1.5, 0.75), (1.75, 0.625)] {
        let resting = waiting.map(|(_, revision)| (Some(opacity), revision));
        assert_eq!(at(0.5, now), resting, "at {now}");
    }
}
