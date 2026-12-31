use super::*;
use crate::view::compositor::property_tree::{EffectNodeId, TransformNodeId};
use crate::view::frame_graph::scene::bounds::Bounds;
use crate::view::frame_graph::scene::tests::world::{Style, VIEW, World, faded, moved_by};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{Command, CommandId};
use crate::view::node_arena::NodeKey;

/// Ends inside a pixel. On the edge of one, rounding can make the target a
/// pixel larger, which is another target.
const HERE: [f32; 4] = [10.25, 10.25, 20.0, 20.0];

/// A faded group with another one inside, each with something of its own.
struct Nested {
    world: World,
    view: View,
    outer: NodeKey,
    inner: NodeKey,
    content: [CommandId; 2],
    retained: RetainedTargets<u32>,
    /// Pixels that may be kept.
    room: u32,
    /// What every command reads.
    input: u32,
    gone: Option<TargetTexture>,
    root_is_kept: bool,
}

/// What is done with the inner target and the outer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    Skip,
    Transient,
    Draw,
    Reuse,
}
use Use::*;

impl Nested {
    fn new(scale: f32) -> Self {
        let mut world = World::default();
        let scroll = Style {
            scroll: Some([-100.0, -50.0]),
            ..Style::default()
        };
        let scroll = world.element(None, scroll);
        let outer = world.element(Some(scroll), faded(0.5));
        let inner = world.element(Some(outer), faded(0.25));
        let content = [
            world.paint(outer, "outer", HERE),
            world.paint(inner, "inner", HERE),
        ];
        Self {
            world,
            view: View {
                scale,
                target_size: [2400, 1800],
                ..VIEW
            },
            outer,
            inner,
            content,
            retained: RetainedTargets::default(),
            room: u32::MAX,
            input: 0,
            gone: None,
            root_is_kept: false,
        }
    }

    /// By the scroll around the group.
    fn move_to(&mut self, x: f32, y: f32) {
        for scroll in self.world.nodes.scrolls.values_mut() {
            scroll.offset = glam::Vec2::new(-x, -y);
        }
    }

    fn fade(&mut self, element: NodeKey, opacity: f32) {
        let effect = self.world.nodes.effects.get_mut(&EffectNodeId(element));
        effect.unwrap().opacity = opacity;
    }

    /// Without uses the root target shows the frame already.
    fn plan_if_needed(&mut self) -> (Option<[Use; 2]>, Vec<TargetTexture>) {
        let targets = self.world.targets(&self.view);
        let mut room = self.room;
        let (input, gone) = (self.input, self.gone);
        let supply = Supply {
            input: &|_| Some(input),
            extent: &extent,
            claim: &mut |(_, target)| {
                let left = room.checked_sub(target.raster.size[0] * target.raster.size[1]);
                room = left.unwrap_or(room);
                left.is_some()
            },
            is_resident: &|texture, _| gone != Some(texture),
            root_is_kept: self.root_is_kept,
        };
        let (uses, released) = self
            .retained
            .plan(&self.world.scene, &targets, &self.view, supply);
        let Some(uses) = uses else {
            return (None, released);
        };
        let uses = uses.iter().map(|target_use| match target_use {
            TargetUse::Skip => Skip,
            TargetUse::Draw(None) => Transient,
            TargetUse::Draw(Some(_)) => Draw,
            TargetUse::Reuse(_) => Reuse,
        });
        let uses: Vec<_> = uses.collect();
        (Some(uses.try_into().unwrap()), released)
    }

    fn plan(&mut self) -> ([Use; 2], Vec<TargetTexture>) {
        let (uses, released) = self.plan_if_needed();
        (uses.unwrap(), released)
    }

    fn frame(&mut self) -> [Use; 2] {
        let uses = self.plan().0;
        self.retained.end(true);
        uses
    }

    fn textures(&self) -> [TargetTexture; 2] {
        let mut textures: Vec<_> = self.retained.held().collect();
        textures.sort_by_key(|texture| texture.0);
        textures.try_into().unwrap()
    }
}

fn extent<C>(command: &Command<C>) -> Option<Bounds> {
    let bounds = command.traits.bounds?;
    Some([bounds.x, bounds.y, bounds.width, bounds.height])
}

#[test]
fn only_what_changed_and_what_shows_it_is_drawn_again() {
    let mut nested = Nested::new(1.0);
    assert_eq!(nested.frame(), [Draw, Draw]);
    assert_eq!(nested.frame(), [Skip, Reuse]);

    // How a target composites is up to its receiver.
    nested.fade(nested.outer, 0.75);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    nested.fade(nested.inner, 0.75);
    assert_eq!(nested.frame(), [Reuse, Draw]);

    let [outer, inner] = nested.content;
    nested.world.change(outer, |_| ());
    assert_eq!(nested.frame(), [Reuse, Draw]);
    nested.world.change(inner, |_| ());
    assert_eq!(nested.frame(), [Draw, Draw]);
    nested.input += 1;
    assert_eq!(nested.frame(), [Draw, Draw]);
    assert_eq!(nested.frame(), [Skip, Reuse]);
}

/// Targets with something left out, and then with it again.
#[test]
fn content_that_goes_and_returns_is_drawn_again() {
    let mut nested = Nested::new(1.0);
    nested.frame();
    let extra = nested.world.paint(nested.inner, "extra", HERE);
    assert_eq!(nested.frame(), [Draw, Draw]);
    nested.world.scene.remove_command(extra).unwrap();
    assert_eq!(nested.frame(), [Draw, Draw]);
    assert_eq!(nested.frame(), [Skip, Reuse]);
}

#[test]
fn moving_by_whole_pixels_draws_nothing_again() {
    // A pixel of 1.5 or 3 is no `f32`, so every place rounds differently.
    for scale in [1.0, 1.5, 2.0, 3.0] {
        let mut nested = Nested::new(scale);
        nested.frame();
        for pixels in (0..500).step_by(7) {
            nested.move_to(100.0 + pixels as f32 / scale, 50.0 + pixels as f32 / scale);
            assert_eq!(nested.frame(), [Skip, Reuse], "{pixels} at {scale}");
        }
        nested.move_to(100.0 + 0.5 / scale, 50.0);
        assert_eq!(nested.frame(), [Draw, Draw], "{scale}");
    }
}

/// Both places are whole pixels, but the group's other content stays.
#[test]
fn moving_inside_a_target_draws_it_again() {
    let mut world = World::default();
    let group = world.element(None, faded(0.5));
    let moving = world.element(Some(group), moved_by(100.0, 0.0));
    world.paint(group, "still", [0.0, 0.0, 300.0, 20.0]);
    world.paint(moving, "moving", [0.0, 0.0, 20.0, 20.0]);
    let mut retained = RetainedTargets::<()>::default();
    let mut frame = |world: &mut World| {
        let targets = world.targets(&VIEW);
        let supply = Supply {
            input: &|_| None,
            extent: &extent,
            claim: &mut |_| true,
            is_resident: &|_, _| true,
            root_is_kept: false,
        };
        let uses = retained.plan(&world.scene, &targets, &VIEW, supply).0;
        retained.end(true);
        uses.unwrap()
    };
    let drawn = frame(&mut world);
    // Too little to see, until it adds up.
    let mut redrawn = 0;
    for step in 1..=60 {
        let id = TransformNodeId(moving);
        let transform = world.nodes.transforms.get_mut(&id).unwrap();
        transform.local_matrix.w_axis.x = 160.0 + step as f32 / 1000.0;
        redrawn += frame(&mut world)
            .iter()
            .filter(|&&target_use| matches!(target_use, TargetUse::Draw(_)))
            .count();
    }
    assert!(!drawn.is_empty());
    // At first for the 60 pixels, then for every 1/256 of one.
    assert!((10..=20).contains(&redrawn), "{redrawn}");
}

#[test]
fn a_frame_that_is_not_submitted_only_costs_what_it_drew() {
    let mut nested = Nested::new(1.0);
    nested.frame();
    let textures = nested.textures();
    assert_eq!(nested.plan().0, [Skip, Reuse]);
    nested.retained.end(false);
    assert_eq!(nested.frame(), [Skip, Reuse]);

    // The outer target draws again and still shows the inner one.
    let content = nested.content[0];
    nested.world.scene.remove_command(content).unwrap();
    assert_eq!(nested.plan(), ([Reuse, Draw], vec![]));
    nested.retained.end(false);
    // Nothing says how this frame ended.
    assert_eq!(nested.plan(), ([Reuse, Draw], vec![]));
    assert_eq!(nested.frame(), [Reuse, Draw]);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    assert_eq!(nested.textures(), textures);
}

#[test]
fn only_targets_nothing_shows_make_room() {
    let mut nested = Nested::new(1.0);
    nested.frame();
    let [inner, outer] = nested.textures();
    nested.plan();
    assert_eq!(nested.retained.release_unshown(), [inner]);
    assert_eq!(nested.retained.held().collect::<Vec<_>>(), [outer]);
    nested.retained.end(true);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    nested.fade(nested.inner, 0.5);
    assert_eq!(nested.frame(), [Draw, Draw]);
}

#[test]
fn a_target_with_something_missing_is_drawn_again() {
    let mut nested = Nested::new(1.0);
    nested.frame();
    let [first, _] = nested.textures();
    nested.input += 1;
    nested.plan();
    nested
        .retained
        .distrust(&FxHashSet::from_iter([first]), true);
    nested.retained.end(true);
    let [held] = nested.retained.held().collect::<Vec<_>>()[..] else {
        panic!("one of two");
    };
    assert_ne!(held, first);
    nested.frame();
    assert_eq!(nested.frame(), [Skip, Reuse]);
}

/// The receiver depends on what its target would hold, kept or not.
#[test]
fn targets_without_room_are_drawn_only_for_a_receiver_that_is() {
    let mut nested = Nested::new(1.0);
    nested.frame();
    let [inner, _] = nested.textures();
    nested.room = 0;
    let (uses, released) = nested.plan();
    assert_eq!((uses, released.len()), ([Transient, Transient], 2));
    nested.retained.end(true);
    assert_eq!(nested.frame(), [Transient, Transient]);

    nested.room = u32::MAX;
    assert_eq!(nested.frame(), [Draw, Draw]);
    // Gone, but nothing would have shown it.
    nested.gone = Some(inner);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    nested.fade(nested.inner, 0.5);
    assert_eq!(nested.frame(), [Draw, Draw]);

    let [outer, inner] = nested.content;
    nested.world.scene.remove_command(outer).unwrap();
    nested.world.scene.remove_command(inner).unwrap();
    let targets = nested.world.targets(&VIEW);
    let supply = Supply {
        input: &|_| None,
        extent: &extent,
        claim: &mut |_| true,
        is_resident: &|_, _| true,
        root_is_kept: false,
    };
    let retained = &mut nested.retained;
    let (uses, released) = retained.plan(&nested.world.scene, &targets, &VIEW, supply);
    assert_eq!((uses.unwrap().len(), released.len()), (0, 2));
}

#[test]
fn a_frame_like_the_last_submitted_one_is_not_drawn() {
    let mut nested = Nested::new(1.0);
    nested.root_is_kept = true;
    // There is no last one yet.
    nested.frame();
    // Not even with targets that no longer exist, as nothing shows them.
    nested.gone = Some(nested.textures()[1]);
    assert_eq!(nested.plan_if_needed(), (None, vec![]));
    assert_eq!(nested.plan_if_needed(), (None, vec![]));
    nested.gone = None;

    nested.fade(nested.outer, 0.75);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    assert_eq!(nested.plan_if_needed().0, None);
    nested.view.target_size[0] += 1;
    assert_eq!(nested.frame(), [Skip, Reuse]);
    nested.root_is_kept = false;
    assert_eq!(nested.frame(), [Skip, Reuse]);
    nested.root_is_kept = true;
    assert_eq!(nested.plan_if_needed().0, None);

    // The last one missed something, or did not get submitted.
    nested.input += 1;
    nested.plan();
    nested.retained.distrust(&FxHashSet::default(), false);
    nested.retained.end(true);
    assert_eq!(nested.plan().0, [Skip, Reuse]);
    nested.retained.end(false);
    assert_eq!(nested.frame(), [Skip, Reuse]);
    assert_eq!(nested.plan_if_needed().0, None);
}

/// What moved too little to be drawn again is drawn where it is by then, once
/// something else changes. From there on it counts how far it moves.
#[test]
fn drawing_again_draws_everything_where_it_is_now() {
    let mut world = World::default();
    let group = world.element(None, faded(0.5));
    let moving = world.element(Some(group), moved_by(100.0, 0.0));
    let still = world.paint(group, "still", [0.0, 0.0, 300.0, 20.0]);
    world.paint(moving, "moving", [0.0, 0.0, 20.0, 20.0]);
    let mut retained = RetainedTargets::<()>::default();
    let mut redrawn = |world: &mut World, at: f32| {
        let id = TransformNodeId(moving);
        let transform = world.nodes.transforms.get_mut(&id).unwrap();
        transform.local_matrix.w_axis.x = 100.0 + at;
        let targets = world.targets(&VIEW);
        let supply = Supply {
            input: &|_| None,
            extent: &extent,
            claim: &mut |_| true,
            is_resident: &|_, _| true,
            root_is_kept: false,
        };
        let uses = retained.plan(&world.scene, &targets, &VIEW, supply).0;
        retained.end(true);
        let mut uses = uses.unwrap().into_iter();
        uses.any(|target_use| matches!(target_use, TargetUse::Draw(_)))
    };
    let nearly = 0.75 / 256.0;
    assert!(redrawn(&mut world, 0.0));
    assert!(!redrawn(&mut world, nearly));
    world.change(still, |_| ());
    assert!(redrawn(&mut world, nearly));
    assert!(!redrawn(&mut world, nearly * 2.0));
    // Still near where it was at first.
    assert!(redrawn(&mut world, -nearly * 0.5));
}

/// What reads the target would not see it move at all if only what is drawn
/// again for its own sake counted.
#[test]
fn small_moves_are_changes_once_something_else_is_drawn_again() {
    let mut world = World::default();
    let group = world.element(None, faded(0.5));
    let moving = world.element(Some(group), moved_by(100.0, 0.0));
    let still = world.paint(group, "still", [0.0, 0.0, 300.0, 20.0]);
    world.paint(moving, "moving", [0.0, 50.0, 20.0, 20.0]);
    let glass = world.paint(group, "glass", [100.0, 50.0, 20.0, 20.0]);
    world.change(glass, |traits| traits.backdrop_of = Some(group));
    let mut retained = RetainedTargets::<()>::default();
    let mut changes = |world: &mut World| {
        let targets = world.targets(&VIEW);
        let supply = Supply {
            input: &|_| None,
            extent: &extent,
            claim: &mut |_| true,
            is_resident: &|_, _| true,
            root_is_kept: false,
        };
        retained.plan(&world.scene, &targets, &VIEW, supply);
        let mut changes = retained.take_changes().into_values();
        let changes = changes.find(|changes| !changes.all.is_empty());
        changes.map_or(0, |changes| changes.all.len())
    };
    changes(&mut world);
    world.change(still, |_| ());
    let of_one = changes(&mut world);
    let transform = world.nodes.transforms.get_mut(&TransformNodeId(moving));
    transform.unwrap().local_matrix.w_axis.x += 0.001;
    assert_eq!(changes(&mut world), 0);
    world.change(still, |_| ());
    assert_eq!(changes(&mut world), of_one * 2);
}
