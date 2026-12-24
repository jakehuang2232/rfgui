//! Frames recorded on from the one before, against frames from scratch.

use super::*;
use crate::style::{
    BorderRadius, BoxShadow, ClipMode, Color, ColorLike, Opacity, Position, ScrollDirection,
};
use crate::view::ElementDescriptor;
use crate::view::compositor::property_tree::PropertyStoreStamp;
use crate::view::frame_graph::scene::OrderItem;
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::scene_recorder::traits::fades_exactly;
use crate::view::paint::tests::anchor_parent_self_clip_shadow_root;
use crate::view::paint::tests::scene_tests::Random;
use crate::view::renderer_adapter::{arena_insert_child, arena_remove_child};
use crate::view::test_support::measure_and_place;
use crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty;

const SIZE: f32 = 300.0;

/// A tree, and everything a viewport keeps of its scene.
struct World {
    arena: NodeArena,
    root: NodeKey,
    next_id: u64,
    properties: PropertyTrees,
    generations: PaintGenerationTracker,
    recorder: SceneRecorder,
    planner: ScenePlanner,
    planned: Option<PropertyStoreStamp>,
}

fn boxed(size: [f32; 2], color: Color) -> Style {
    let mut style = Style::new();
    let layout = Layout::flow().column().into();
    style.insert(PropertyId::Layout, ParsedValue::Layout(layout));
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(size[0])));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(size[1])));
    style.insert(PropertyId::BackgroundColor, ParsedValue::color_like(color));
    style
}

impl World {
    fn new() -> Self {
        let mut arena = new_test_arena();
        let mut root = Element::new_with_id(0xd5_0000, 0.0, 0.0, SIZE, SIZE);
        root.apply_style(boxed([SIZE; 2], Color::rgb(240, 240, 240)));
        let root = commit_element(&mut arena, Box::new(root));
        Self {
            arena,
            root,
            next_id: 0xd5_0001,
            properties: PropertyTrees::default(),
            generations: PaintGenerationTracker::default(),
            recorder: SceneRecorder::default(),
            planner: ScenePlanner::default(),
            planned: None,
        }
    }

    fn insert(&mut self, parent: NodeKey, index: usize, style: Style) {
        let mut element = Element::new_with_id(self.next_id, 0.0, 0.0, 0.0, 0.0);
        self.next_id += 1;
        element.apply_style(style);
        let new = ElementDescriptor::leaf(Box::new(element));
        arena_insert_child(&mut self.arena, parent, index, new);
    }

    /// A list too long to be walked as a whole.
    fn insert_long_list(&mut self) {
        let mut scroller = boxed([200.0, 150.0], Color::rgb(220, 220, 220));
        let direction = ParsedValue::ScrollDirection(ScrollDirection::Vertical);
        scroller.insert(PropertyId::ScrollDirection, direction);
        self.insert(self.root, 0, scroller);
        let list = self.arena.children_of(self.root)[0];
        for row in 0..40 {
            let style = boxed([180.0, 12.0], Color::rgb(6 * row, 20, 30));
            self.insert(list, usize::from(row), style);
        }
    }

    fn restyle(&mut self, key: NodeKey, style: Style) {
        get_element_mut::<Element>(&self.arena, key).apply_style(style);
    }

    fn reorder(&mut self, parent: NodeKey, order: impl FnOnce(&mut Vec<NodeKey>)) {
        let mut children = self.arena.children_of(parent);
        order(&mut children);
        self.arena.set_children(parent, children.clone());
        self.arena
            .mutate_element_with_invalidation(parent, |element, cx| {
                let element = element.as_any_mut().downcast_mut::<Element>().unwrap();
                let _previous = element.replace_children(cx.arena(), children);
                cx.invalidate(DirtyFlags::ALL);
            });
    }

    /// All below the root, parents first.
    fn below_root(&self) -> Vec<NodeKey> {
        let mut keys = self.arena.children_of(self.root);
        let mut index = 0;
        while let Some(&key) = keys.get(index) {
            keys.extend(self.arena.children_of(key));
            index += 1;
        }
        keys
    }

    /// The deltas of the frame. What was kept makes no other difference.
    fn frame(&mut self, left_out: &FxHashSet<NodeKey>, label: &str) -> Vec<SceneDelta> {
        let measure = LayoutConstraints {
            max_width: SIZE,
            max_height: SIZE,
            viewport_width: SIZE,
            viewport_height: SIZE,
            percent_base_width: Some(SIZE),
            percent_base_height: Some(SIZE),
        };
        let place = LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: SIZE,
            available_height: SIZE,
            viewport_width: SIZE,
            viewport_height: SIZE,
            percent_base_width: Some(SIZE),
            percent_base_height: Some(SIZE),
        };
        measure_and_place(&mut self.arena, self.root, measure, place);
        clear_subtree_dirty_flags_with_arena_dirty(&mut self.arena, self.root, DirtyFlags::ALL);
        let roots = [self.root];
        self.properties.sync(&self.arena, &roots);
        self.generations.sync(&self.arena, &roots, &self.properties);

        let mut from_scratch = PropertyTrees::default();
        from_scratch.sync(&self.arena, &roots);
        let snaps = [&self.properties, &from_scratch].map(|trees| {
            let snaps = trees.snaps.iter().map(|(id, node)| (*id, *node));
            snaps.collect::<rustc_hash::FxHashMap<_, _>>()
        });
        assert_eq!(snaps[0], snaps[1], "{label}");

        let mut fresh = SceneRecorder::default();
        let [kept_out, fresh_out] = [&mut self.recorder, &mut fresh].map(|recorder| {
            let mut left_out = left_out.clone();
            recorder.record(
                &self.arena,
                &roots,
                &self.properties,
                &self.generations,
                &mut left_out,
            );
            left_out
        });
        assert_eq!(kept_out, fresh_out, "{label}");
        let [kept, new] = [&self.recorder, &fresh].map(|recorder| {
            let frame = recorder.recorded_frame(&self.arena, &self.properties);
            let clips = recorder.scene().child_clips();
            let clips = self
                .below_root()
                .into_iter()
                .map(|key| clips.get(key).copied());
            format!("{frame:?} {:?}", clips.collect::<Vec<_>>())
        });
        assert_eq!(kept, new, "{label}");
        let deltas = self.recorder.take_deltas();
        self.plan(&deltas, label);
        deltas
    }

    /// The deltas tell the planner of every change.
    fn plan(&mut self, deltas: &[SceneDelta], label: &str) {
        let view = View {
            scale: 1.0,
            host_offset: [0.0; 2],
            incoming_scissor: None,
            target_size: [SIZE as u32; 2],
            max_texture_dimension: 8192,
        };
        let nodes = &self.properties;
        let last = self.planned.replace(nodes.property_store_stamp());
        let written = last.and_then(|last| nodes.property_writes_since(&last));
        let scene = self.recorder.scene();
        let written = written.as_deref();
        let properties = Properties { nodes, written };
        self.planner
            .plan(scene, deltas, properties, &view, fades_exactly);
        let mut fresh = ScenePlanner::default();
        let properties = Properties {
            nodes,
            written: None,
        };
        fresh.plan(scene, &[], properties, &view, fades_exactly);
        assert_eq!(self.planner.isolation(), fresh.isolation(), "{label}");
        assert_eq!(self.planner.targets(), fresh.targets(), "{label}");
    }
}

fn random_style(random: &mut Random) -> Style {
    let mut channel = || random.below(256) as u8;
    let color = Color::rgb(channel(), channel(), channel());
    let size = [0, 1].map(|_| match random.below(8) {
        0 => 0.0,
        other => other as f32 * 17.25,
    });
    let mut style = boxed(size, color);
    let at = [0, 1].map(|_| random.below(400) as f32 * 0.75 - 60.0);
    let position = Position::absolute()
        .left(Length::px(at[0]))
        .top(Length::px(at[1]));
    let position = match random.below(8) {
        0 => position,
        1 => position.clip(ClipMode::AnchorParent),
        2 => position.clip(ClipMode::Viewport),
        _ => Position::static_(),
    };
    style.insert(PropertyId::Position, ParsedValue::position(position));
    let opacity = if random.one_in(5) { 0.5 } else { 1.0 };
    style.insert(
        PropertyId::Opacity,
        ParsedValue::Opacity(Opacity::new(opacity)),
    );
    let radius = if random.one_in(4) { 6.0 } else { 0.0 };
    style.set_border_radius(BorderRadius::uniform(Length::px(radius)));
    let scroll = match random.below(6) {
        0 => ScrollDirection::Both,
        _ => ScrollDirection::None,
    };
    style.insert(
        PropertyId::ScrollDirection,
        ParsedValue::ScrollDirection(scroll),
    );
    let shadow = BoxShadow::new().offset_x(4.0).color(color);
    style.set_box_shadow(if random.one_in(6) {
        vec![shadow]
    } else {
        Vec::new()
    });
    style
}

#[test]
fn it_does_not_matter_what_was_kept() {
    let mut kept = 0;
    for seed in 0..60 {
        let mut random = Random(seed);
        let mut world = World::new();
        if seed % 2 == 1 {
            world.insert_long_list();
        }
        let most = world.below_root().len() + 15;
        for frame in 0..40 {
            for _ in 0..random.below(4) {
                let mut keys = world.below_root();
                keys.insert(0, world.root);
                let key = keys[random.below(keys.len())];
                let children = world.arena.children_of(key).len();
                match random.below(8) {
                    0 | 1 if keys.len() <= most => {
                        let style = random_style(&mut random);
                        world.insert(key, random.below(children + 1), style);
                    }
                    2 if children > 0 => {
                        arena_remove_child(&mut world.arena, key, random.below(children));
                    }
                    3 if children > 1 => {
                        let [a, b] = [0, 1].map(|_| random.below(children));
                        world.reorder(key, |children| children.swap(a, b));
                    }
                    4 => {
                        let offset = (random.below(30) as f32, random.below(30) as f32);
                        get_element_mut::<Element>(&world.arena, key).set_scroll_offset(offset);
                    }
                    5 => {
                        let opacity = random.below(5) as f32 * 0.25;
                        get_element_mut::<Element>(&world.arena, key).set_opacity(opacity);
                    }
                    6 if children > 1 => {
                        for _ in 0..3 {
                            let style = random_style(&mut random);
                            let child = world.arena.children_of(key)[random.below(children)];
                            world.restyle(child, style);
                        }
                    }
                    _ if key != world.root => {
                        let style = random_style(&mut random);
                        world.restyle(key, style);
                    }
                    _ => {}
                }
            }
            let mut left_out = FxHashSet::default();
            if random.one_in(6) {
                let keys = world.below_root();
                left_out.extend((!keys.is_empty()).then(|| keys[random.below(keys.len())]));
            }
            let label = format!("seed {seed}, frame {frame}");
            world.frame(&left_out, &label);
            kept += world.recorder.stats.kept_subtrees;
            // A frame without a change is not always between two others.
            if left_out.is_empty() && random.one_in(2) {
                assert_eq!(world.frame(&left_out, &label), [], "{label}");
                assert_eq!(world.recorder.stats.walked_nodes, 0, "{label}");
            }
        }
    }
    assert!(kept > 1000, "{kept}");
}

#[test]
fn only_what_changes_is_in_the_deltas() {
    let mut world = World::new();
    let root = world.root;
    for index in 0..4 {
        let color = Color::rgb(10 * index, 20, 30);
        world.insert(root, index as usize, boxed([40.0, 20.0], color));
    }
    let none = FxHashSet::default();
    world.frame(&none, "first");
    let children = world.arena.children_of(root);

    world.restyle(children[1], boxed([40.0, 20.0], Color::rgb(200, 0, 0)));
    let deltas = world.frame(&none, "color");
    assert!(
        matches!(deltas[..], [SceneDelta::UpdateContent { .. }]),
        "{deltas:?}"
    );
    assert_eq!(world.recorder.stats.recorded_nodes, 1);

    // A value of a property node is none of the scene's business. Whether
    // there is one is.
    get_element_mut::<Element>(&world.arena, children[1]).set_opacity(0.5);
    let deltas = world.frame(&none, "fades");
    assert!(
        matches!(deltas[..], [SceneDelta::Regroup { .. }]),
        "{deltas:?}"
    );
    get_element_mut::<Element>(&world.arena, children[1]).set_opacity(0.25);
    assert_eq!(world.frame(&none, "fades on"), []);
    assert_eq!(world.recorder.stats.recorded_nodes, 0);

    world.reorder(root, |children| children.swap(0, 3));
    let deltas = world.frame(&none, "order");
    let is_move = |delta: &SceneDelta| matches!(delta, SceneDelta::Move { .. });
    assert!(
        !deltas.is_empty() && deltas.iter().all(is_move),
        "{deltas:?}"
    );

    // The others keep their place when one leaves.
    arena_remove_child(&mut world.arena, root, 2);
    let deltas = world.frame(&none, "removal");
    assert!(
        matches!(deltas[..], [SceneDelta::RemoveSegment { .. }]),
        "{deltas:?}"
    );
}

/// The shadow is only told apart in a frame of one chunk.
#[test]
fn outer_shadows_leave_the_clip_of_a_lone_element() {
    let (mut arena, mut roots) = anchor_parent_self_clip_shadow_root();
    let other = commit_element(
        &mut arena,
        Box::new(Element::new_with_id(0xd5_1000, 0.0, 0.0, 10.0, 10.0)),
    );
    let lone = roots[0];
    let mut recorder = SceneRecorder::default();
    let mut segments_before = None;
    for is_alone in [true, true, false, true, false] {
        roots.truncate(1);
        roots.extend((!is_alone).then_some(other));
        let (properties, generations) = synced(&arena, &roots);
        let frame = record_surface_dag_frame_artifact_cached(
            &arena,
            &roots,
            &properties,
            &generations,
            &mut recorder,
        );
        let clip = frame.chunks[0].properties.clip;
        assert!(clip.is_some());
        let scene = recorder.scene();
        let mut shadow_clips = Vec::new();
        let mut segments = Vec::new();
        for item in scene.paint_order() {
            let OrderItem::Command(id) = item else {
                continue;
            };
            let groups = scene.groups(scene.parent(item).unwrap()).unwrap();
            if groups.snap.unwrap().0 != lone {
                continue;
            }
            if matches!(
                scene.command(id).unwrap().params,
                PaintOp::PreparedShadow(_)
            ) {
                shadow_clips.push(groups.clip);
            } else {
                assert_eq!(groups.clip, clip);
            }
            segments.push(id);
        }
        assert_eq!(shadow_clips, [clip.filter(|_| !is_alone)]);
        // It is always the same commands.
        assert_eq!(*segments_before.get_or_insert(segments.clone()), segments);
    }
}

#[test]
fn a_node_is_tracked_while_it_finds_itself_and_its_children() {
    let mut arena = new_test_arena();
    let element = |id| Box::new(Element::new_with_id(id, 0.0, 0.0, 10.0, 10.0));
    let parent = commit_element(&mut arena, element(0x9980));
    let child = commit_child(&mut arena, parent, element(0x9981));
    let mut subtrees = Subtrees::default();
    let mut frame = 0;
    let mut is_closed = |arena: &NodeArena| {
        frame += 1;
        subtrees.begin(arena, frame, None);
        subtrees.observe(arena, parent).is_closed
    };
    assert!(is_closed(&arena));
    arena.set_parent(child, None);
    assert!(!is_closed(&arena));
    arena.set_parent(child, Some(parent));
    assert!(is_closed(&arena));
    let alias = commit_element(&mut arena, element(0x9980));
    assert!(!is_closed(&arena));
    arena.remove_subtree(alias);
    arena.refresh_stable_id_index();
    assert!(is_closed(&arena));
}

/// May be another one every time.
struct LiveColor;

impl ColorLike for LiveColor {
    fn box_clone(&self) -> Box<dyn ColorLike> {
        Box::new(Self)
    }

    fn to_rgba_f32(&self) -> [f32; 4] {
        [1.0; 4]
    }
}

#[test]
fn what_is_known_about_a_long_list_is_what_a_look_at_all_of_it_finds() {
    let mut random = Random(3);
    let mut arena = new_test_arena();
    let element = |id| Box::new(Element::new_with_id(id, 0.0, 0.0, 10.0, 10.0));
    let list = commit_element(&mut arena, element(0x9a_0000));
    let rows = [(); 80].map(|_| {
        let id = 0x9a_0001 + arena.children_of(list).len() as u64;
        commit_child(&mut arena, list, element(id))
    });
    let mut known = Subtrees::default();
    let mut last_mutation = None;
    let mut differ = 0;
    let mut last = None;
    for frame in 1..3000 {
        for _ in 0..random.below(4) {
            let row = rows[random.below(rows.len())];
            // Few are anything but plain, or no list would be for long.
            let position = match random.below(24) {
                0..=2 => Position::absolute().clip(ClipMode::Viewport),
                3 => {
                    get_element_mut::<Element>(&arena, row).set_background_color(LiveColor);
                    continue;
                }
                4 => {
                    arena.set_parent(row, None);
                    continue;
                }
                _ => Position::static_(),
            };
            for row in [row, rows[random.below(rows.len())]] {
                let mut style = Style::new();
                style.insert(
                    PropertyId::Position,
                    ParsedValue::position(position.clone()),
                );
                get_element_mut::<Element>(&arena, row).apply_style(style);
            }
        }
        if random.one_in(6) {
            for row in rows {
                let mut style = Style::new();
                let position = ParsedValue::position(Position::static_());
                style.insert(PropertyId::Position, position);
                // Even the same parent counts as a change of the tree.
                if arena.parent_of(row).is_none() {
                    arena.set_parent(row, Some(list));
                }
                let mut row = get_element_mut::<Element>(&arena, row);
                row.apply_style(style);
                row.set_background_color_value(Color::rgb(1, 2, 3));
            }
        }
        known.begin(&arena, frame, last_mutation);
        last_mutation = Some(arena.mutation_clock());
        let mut fresh = Subtrees::default();
        fresh.begin(&arena, frame, None);
        // It is not asked about in every frame.
        if random.one_in(4) {
            continue;
        }
        let [known, fresh] = [&mut known, &mut fresh].map(|subtrees| {
            let subtree = subtrees.observe(&arena, list);
            (subtree.is_closed, subtree.late.clone())
        });
        assert_eq!(known, fresh, "frame {frame}");
        differ += usize::from(last.replace(known.clone()) != Some(known));
    }
    assert!(differ > 500, "{differ}");
}

/// What is relative to its own frame stays the same when that moves.
#[test]
fn only_what_is_in_the_viewport_changes_with_a_move() {
    let mut arena = new_test_arena();
    let element = Element::new_with_id(0x9990, 0.0, 0.0, 10.0, 10.0);
    let owner = commit_element(&mut arena, Box::new(element));
    let mut inputs = Inputs::default();
    inputs.mutation = arena.subtree_mutation_revision(owner);
    inputs.translation = arena.subtree_translation_revision(owner);
    let is_same = |arena: &NodeArena, is_in_viewport| {
        let subtree = SubtreeFlags {
            is_in_viewport,
            ..SubtreeFlags::default()
        };
        inputs.is_as_in(arena, owner, subtree)
    };
    assert!(is_same(&arena, false) && is_same(&arena, true));
    arena.with_element_translated(owner, |_, _| ());
    assert!(is_same(&arena, false));
    assert!(!is_same(&arena, true));
}
