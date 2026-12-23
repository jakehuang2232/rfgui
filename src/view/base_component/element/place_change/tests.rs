use super::*;
use crate::style::{BorderRadius, Color, Layout, Length, ParsedValue, Position, PropertyId, Style};
use crate::view::test_support::{
    commit_child, commit_element, get_element_mut, measure_and_place, new_test_arena,
};

const VIEWPORT: [f32; 2] = [400.0, 300.0];

/// A host holding an absolutely positioned column ("wrapper"): a spacer,
/// then a box holding a leaf and an absolutely positioned box at its bottom
/// edge. New insets of the wrapper move the box and both of its children
/// without changing them, and without measuring anything.
struct Scene {
    arena: NodeArena,
    host: NodeKey,
    wrapper: NodeKey,
    mover: NodeKey,
    leaf: NodeKey,
    floater: NodeKey,
}

fn sized(width: f32, height: Option<f32>) -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().into()),
    );
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
    style.insert(
        PropertyId::Height,
        height.map_or(ParsedValue::Auto, |h| ParsedValue::Length(Length::px(h))),
    );
    style
}

fn painted(width: f32, height: f32) -> Style {
    let mut style = sized(width, Some(height));
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(30, 120, 200)),
    );
    style
}

fn at(mut style: Style, position: Position) -> Style {
    style.insert(PropertyId::Position, ParsedValue::position(position));
    style
}

fn wrapper_at(left: f32, top: f32) -> Style {
    at(
        sized(200.0, Some(100.0)),
        Position::absolute()
            .left(Length::px(left))
            .top(Length::px(top)),
    )
}

fn floater_style(left: f32) -> Style {
    at(
        painted(40.0, 20.0),
        Position::absolute()
            .left(Length::px(left))
            .bottom(Length::px(0.0)),
    )
}

impl Scene {
    fn new() -> Self {
        let mut arena = new_test_arena();
        let element = |id: u64, style: Style| {
            let mut element = Element::new_with_id(id, 0.0, 0.0, 0.0, 0.0);
            element.apply_style(style);
            Box::new(element)
        };
        // Rounded corners make the host clip, and so cull, its children.
        let mut host_style = sized(VIEWPORT[0], Some(VIEWPORT[1]));
        host_style.set_border_radius(BorderRadius::uniform(Length::px(4.0)));
        let host = commit_element(&mut arena, element(0x9a00, host_style));
        let wrapper = commit_child(&mut arena, host, element(0x9a05, wrapper_at(0.0, 0.0)));
        commit_child(
            &mut arena,
            wrapper,
            element(0x9a01, sized(200.0, Some(10.0))),
        );
        let mover = commit_child(&mut arena, wrapper, element(0x9a02, painted(200.0, 60.0)));
        let leaf = commit_child(&mut arena, mover, element(0x9a03, painted(50.0, 20.0)));
        let floater = commit_child(&mut arena, mover, element(0x9a04, floater_style(0.0)));
        let mut scene = Self {
            arena,
            host,
            wrapper,
            mover,
            leaf,
            floater,
        };
        scene.frame();
        scene
    }

    /// Gives the wrapper new insets, as the placement-only update does, and
    /// lays out. Returns whether that mutated the wrapper.
    fn move_wrapper(&mut self, left: f32, top: f32) -> bool {
        let (change, mutated) = self.restyle(self.wrapper, &wrapper_at(left, top));
        assert_eq!(change, NodeChange::Move);
        mutated
    }

    /// Writes `style` through the placement-only update, notes the change as
    /// it classifies it, and lays out. Returns that classification and
    /// whether, after the place, `key` mutated.
    fn restyle(&mut self, key: NodeKey, style: &Style) -> (NodeChange, bool) {
        let before = self.arena.mutation_revision(key);
        let change = self
            .arena
            .with_element_taken_ref_classified(key, |element, _| {
                let change = element
                    .as_any_mut()
                    .downcast_mut::<Element>()
                    .unwrap()
                    .apply_placement_style(&Rc::new(style.clone()));
                (change, None)
            })
            .unwrap();
        match change {
            NodeChange::Move => self.arena.mark_moved_dirty(key, DirtyFlags::RUNTIME),
            _ => self.arena.mark_dirty(key, DirtyFlags::RUNTIME),
        }
        self.frame();
        (change, self.arena.mutation_revision(key) != before)
    }

    /// Lays out one frame and leaves every node clean, as a finished frame.
    fn frame(&mut self) {
        let [width, height] = VIEWPORT;
        measure_and_place(
            &mut self.arena,
            self.host,
            LayoutConstraints {
                max_width: width,
                max_height: height,
                viewport_width: width,
                viewport_height: height,
                percent_base_width: Some(width),
                percent_base_height: Some(height),
            },
            LayoutPlacement {
                parent_x: 0.0,
                parent_y: 0.0,
                visual_offset_x: 0.0,
                visual_offset_y: 0.0,
                available_width: width,
                available_height: height,
                viewport_width: width,
                viewport_height: height,
                percent_base_width: Some(width),
                percent_base_height: Some(height),
            },
        );
        assert!(
            crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
                &mut self.arena,
                self.host,
                DirtyFlags::ALL,
            )
        );
    }

    /// Reads `key` without the arena's tracked mutable access.
    fn read<R>(&self, key: NodeKey, f: impl FnOnce(&Element) -> R) -> R {
        let node = self.arena.get(key).unwrap();
        f(node.element.as_any().downcast_ref::<Element>().unwrap())
    }

    fn y(&self, key: NodeKey) -> f32 {
        self.read(key, |element| element.layout_state.layout_position.y)
    }

    fn should_render(&self, key: NodeKey) -> bool {
        self.read(key, |element| element.layout_state.should_render)
    }

    /// The node's own and subtree mutation revisions.
    fn revisions(&self, key: NodeKey) -> (Option<u64>, Option<u64>) {
        (
            self.arena.mutation_revision(key),
            self.arena.subtree_mutation_revision(key),
        )
    }
}

/// The wrapper's in-flow box and that box's in-flow and absolutely
/// positioned children only move: no mutation revision of theirs advances,
/// their translation does, and the move history, not the mutation history,
/// names an own move for observers of the edge. Nor does the moved wrapper
/// enter the mutation history. Moving back and moving again stays a move.
#[test]
fn own_move_on_either_place_path_is_not_a_mutation() {
    let mut scene = Scene::new();
    let moved = [scene.mover, scene.leaf, scene.floater];
    let revisions = moved.map(|key| scene.revisions(key));
    for (left, top) in [(30.0, 40.0), (30.0, 40.0), (0.0, 0.0), (12.5, 7.25)] {
        let before = moved.map(|key| (scene.arena.translation_revision(key), scene.y(key)));
        let clocks = (scene.arena.mutation_clock(), scene.arena.move_clock());
        assert!(!scene.move_wrapper(left, top), "the wrapper only moved");
        let mutated = scene.arena.mutated_nodes_since(clocks.0).unwrap();
        let own_moves = scene.arena.moved_nodes_since(clocks.1).unwrap();
        // Its dirty bits were observed with the move, not as a mutation.
        assert!(!mutated.contains(&scene.wrapper));
        for (key, (translation, y)) in moved.into_iter().zip(before) {
            if scene.y(key) != y {
                assert_ne!(scene.arena.translation_revision(key), translation);
            }
            assert!(!mutated.contains(&key));
        }
        assert_eq!(moved.map(|key| scene.revisions(key)), revisions);
        // The absolute path places the floater in full: an own move.
        assert_eq!(
            own_moves.contains(&scene.floater),
            scene.y(scene.floater) != before[2].1
        );
    }
}

/// A move that changes anything a recording reads is a mutation: here the
/// wrapper's culling, as it leaves the host's clip, and then other paint
/// inputs of a place, as the witness compares them.
#[test]
fn move_with_another_change_is_a_mutation() {
    let mut scene = Scene::new();
    assert!(scene.should_render(scene.wrapper));
    assert!(scene.move_wrapper(0.0, 2000.0), "culled wrapper");
    assert!(!scene.should_render(scene.wrapper));
    assert!(!scene.move_wrapper(0.0, 2400.0), "still culled");
    assert!(scene.move_wrapper(0.0, 0.0), "shown again");

    let mut mover = get_element_mut::<Element>(&scene.arena, scene.mover);
    let before = mover.place_witness(&scene.arena);
    assert_eq!(
        mover.place_change_since(&before, &scene.arena),
        NodeChange::Move
    );
    mover.layout_state.layout_size.width += 1.0;
    assert_eq!(
        mover.place_change_since(&before, &scene.arena),
        NodeChange::Mutation
    );
    mover.layout_state.layout_size.width -= 1.0;
    mover.set_background_color(Color::rgb(1, 2, 3));
    assert_eq!(
        mover.place_change_since(&before, &scene.arena),
        NodeChange::Mutation
    );
}

/// Only new insets of the same position rule are a move.
#[test]
fn placement_style_with_new_insets_only_is_a_move() {
    let scene = Scene::new();
    let mut floater = get_element_mut::<Element>(&scene.arena, scene.floater);
    assert_eq!(
        floater.apply_placement_style(&Rc::new(floater_style(12.0))),
        NodeChange::Move
    );
    let mut viewport_clip = floater_style(12.0);
    viewport_clip.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(12.0))
                .bottom(Length::px(0.0))
                .clip(ClipMode::Viewport),
        ),
    );
    assert_eq!(
        floater.apply_placement_style(&Rc::new(viewport_clip)),
        NodeChange::Mutation
    );
}

/// Property sync and paint generations of `scene`, as a frame takes them.
fn observe(
    scene: &Scene,
    trees: &mut crate::view::compositor::PropertyTrees,
    generations: &mut crate::view::compositor::PaintGenerationTracker,
) {
    trees.sync(&scene.arena, &[scene.host]);
    generations.sync_arena(&scene.arena, &[scene.host], trees);
}

/// Where each node's spatial edge places it.
fn edges(
    scene: &Scene,
    trees: &crate::view::compositor::PropertyTrees,
) -> Vec<
    Option<(
        crate::view::compositor::property_tree::SpatialPositionReference,
        [f32; 2],
    )>,
> {
    let keys = [scene.wrapper, scene.mover, scene.leaf, scene.floater];
    keys.map(|key| {
        trees
            .layout_position_snapshot_for(
                crate::view::compositor::property_tree::LayoutPositionNodeId(key),
            )
            .map(|edge| (edge.reference, edge.translation_at_scroll_zero.to_array()))
    })
    .to_vec()
}

/// A frame in which nodes only moved updates their spatial edges, as a
/// fresh sync finds them, and observes nothing else: every node replays its
/// paint generations as they were. A node that also changed is observed.
#[test]
fn moved_nodes_update_only_their_spatial_edges() {
    let mut scene = Scene::new();
    let mut trees = crate::view::compositor::PropertyTrees::default();
    let mut generations = crate::view::compositor::PaintGenerationTracker::default();
    observe(&scene, &mut trees, &mut generations);
    observe(&scene, &mut trees, &mut generations);
    let keys = [
        scene.host,
        scene.wrapper,
        scene.mover,
        scene.leaf,
        scene.floater,
    ];
    let local = |generations: &crate::view::compositor::PaintGenerationTracker| {
        keys.map(|key| generations.local_generations_for(key))
    };
    let resting = local(&generations);
    let fresh_edges = |scene: &Scene| {
        let mut fresh = crate::view::compositor::PropertyTrees::default();
        fresh.sync(&scene.arena, &[scene.host]);
        edges(scene, &fresh)
    };

    for (left, top) in [(30.0, 40.0), (12.5, 7.25)] {
        let before = edges(&scene, &trees);
        scene.move_wrapper(left, top);
        observe(&scene, &mut trees, &mut generations);
        assert_ne!(edges(&scene, &trees), before);
        assert_eq!(edges(&scene, &trees), fresh_edges(&scene));
        assert_eq!(generations.native_observation_replays, scene.arena.len());
        assert_eq!(local(&generations), resting);
    }

    get_element_mut::<Element>(&scene.arena, scene.mover).set_background_color(Color::rgb(1, 2, 3));
    scene.move_wrapper(0.0, 0.0);
    observe(&scene, &mut trees, &mut generations);
    assert_eq!(edges(&scene, &trees), fresh_edges(&scene));
    let after = local(&generations);
    for (index, key) in keys.into_iter().enumerate() {
        let recolored = after[index].unwrap().self_paint_revision
            != resting[index].unwrap().self_paint_revision;
        assert_eq!(recolored, key == scene.mover, "owner {key:?}");
    }
}

/// A new matrix or origin of a transform the floater keeps only moves it:
/// it does not mutate, its spatial and transform nodes update as a fresh
/// sync finds them, and every paint generation replays. A transform that
/// comes or goes, that culls the floater, or that turns its hidden back to
/// view is a mutation.
#[test]
fn transform_value_change_is_a_move() {
    use crate::style::{Angle, BackfaceVisibility, Rotate, Transform, TransformOrigin, Translate};
    let mut scene = Scene::new();
    let floater = scene.floater;
    let turned = |transform: Transform, origin: TransformOrigin| {
        let mut style = floater_style(0.0);
        style.set_transform(transform);
        style.set_transform_origin(origin);
        style
    };
    let shift = |x: f32, y: f32| Transform::new([Translate::xy(Length::px(x), Length::px(y))]);
    let center = TransformOrigin::center();
    let mut hidden = Style::new();
    hidden.insert(
        PropertyId::BackfaceVisibility,
        ParsedValue::BackfaceVisibility(BackfaceVisibility::Hidden),
    );
    get_element_mut::<Element>(&scene.arena, floater).apply_style(hidden);
    scene.frame();
    assert_eq!(
        scene.restyle(floater, &turned(shift(4.0, 0.0), center)),
        (NodeChange::Mutation, true),
        "a transform comes",
    );

    let mut trees = crate::view::compositor::PropertyTrees::default();
    let mut generations = crate::view::compositor::PaintGenerationTracker::default();
    observe(&scene, &mut trees, &mut generations);
    let resting = generations.local_generations_for(floater);
    // The matrix, origin and parent: the generations count syncs.
    let transform = |trees: &crate::view::compositor::PropertyTrees| {
        trees
            .transform_snapshot_for(crate::view::compositor::property_tree::TransformNodeId(
                floater,
            ))
            .map(|node| (node.local_matrix, node.local_origin, node.parent))
    };
    for style in [
        turned(shift(9.0, 3.0), center),
        turned(
            Transform::new([Rotate::z(Angle::deg(30.0))]),
            TransformOrigin::percent(0.0, 0.0),
        ),
        turned(Transform::new([Rotate::z(Angle::deg(30.0))]), center),
    ] {
        let before = transform(&trees);
        assert_eq!(scene.restyle(floater, &style), (NodeChange::Move, false));
        observe(&scene, &mut trees, &mut generations);
        let mut fresh = crate::view::compositor::PropertyTrees::default();
        fresh.sync(&scene.arena, &[scene.host]);
        assert_ne!(transform(&trees), before);
        assert_eq!(transform(&trees), transform(&fresh));
        assert_eq!(edges(&scene, &trees), edges(&scene, &fresh));
        assert_eq!(generations.native_observation_replays, scene.arena.len());
        assert_eq!(generations.local_generations_for(floater), resting);
    }

    // Leaving the host's clip culls the floater: the place mutates it.
    assert!(scene.should_render(floater));
    assert_eq!(
        scene.restyle(floater, &turned(shift(0.0, 2000.0), center)),
        (NodeChange::Move, true),
    );
    assert!(!scene.should_render(floater));
    assert_eq!(
        scene.restyle(floater, &turned(shift(0.0, 0.0), center)),
        (NodeChange::Move, true),
    );
    let flipped = Transform::new([Rotate::y(Angle::deg(180.0))]);
    assert_eq!(
        scene.restyle(floater, &turned(flipped, center)),
        (NodeChange::Mutation, true),
        "the hidden back turns to view",
    );
    assert_eq!(
        scene.restyle(floater, &turned(Transform::default(), center)),
        (NodeChange::Mutation, true),
        "the transform goes",
    );
}

/// An opacity that stays below 1 changes only the value in the effect node:
/// it does not mutate, the node updates as a fresh sync finds it, and every
/// paint generation replays. Leaving or reaching 1 is a mutation.
#[test]
fn opacity_that_stays_below_one_is_not_a_mutation() {
    use crate::style::Opacity;
    use crate::view::compositor::property_tree::{EffectNodeId, PropertyTrees};
    let mut scene = Scene::new();
    let floater = scene.floater;
    let faded = |opacity: f32, left: f32| {
        let mut style = floater_style(left);
        style.insert(
            PropertyId::Opacity,
            ParsedValue::Opacity(Opacity::new(opacity)),
        );
        style
    };
    assert_eq!(
        scene.restyle(floater, &faded(0.5, 0.0)),
        (NodeChange::Mutation, true),
        "the effect comes",
    );
    let mut trees = PropertyTrees::default();
    let mut generations = crate::view::compositor::PaintGenerationTracker::default();
    observe(&scene, &mut trees, &mut generations);
    let resting = generations.local_generations_for(floater);
    let effect = |trees: &PropertyTrees| {
        trees
            .effect_node_snapshot_for(EffectNodeId(floater))
            .map(|node| (node.opacity, node.parent))
    };
    for (opacity, left) in [(0.25, 0.0), (0.0, 0.0), (0.75, 8.0)] {
        assert_eq!(
            scene.restyle(floater, &faded(opacity, left)),
            (NodeChange::Move, false)
        );
        observe(&scene, &mut trees, &mut generations);
        let mut fresh = PropertyTrees::default();
        fresh.sync(&scene.arena, &[scene.host]);
        assert_eq!(effect(&trees), Some((opacity, None)));
        assert_eq!(effect(&trees), effect(&fresh));
        assert_eq!(edges(&scene, &trees), edges(&scene, &fresh));
        assert_eq!(generations.native_observation_replays, scene.arena.len());
        assert_eq!(generations.local_generations_for(floater), resting);
    }
    assert_eq!(
        scene.restyle(floater, &faded(1.0, 8.0)),
        (NodeChange::Mutation, true),
        "the effect goes",
    );
    observe(&scene, &mut trees, &mut generations);
    assert_eq!(effect(&trees), None);
}
