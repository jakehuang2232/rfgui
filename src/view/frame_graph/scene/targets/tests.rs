use glam::{Mat4, Vec4};

use super::formats::{TargetFormats, WideTargets};
use super::*;
use crate::view::compositor::property_tree::{ClipBehavior, ClipNodeId, ClipNodeRole};
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::tests::world::{
    Style, VIEW, World, composites, drawn, faded, moved_by,
};
use crate::view::frame_graph::schedule::command::Permits;

const HERE: [f32; 4] = [10.0, 10.0, 20.0, 20.0];

fn transformed(matrix: Mat4) -> Style {
    Style {
        transform: Some(matrix),
        ..Style::default()
    }
}

/// Divides by more the lower a point lies.
fn perspective() -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    matrix.y_axis.w = 0.01;
    matrix
}

fn reasons(targets: &Targets) -> Vec<DeadReason> {
    targets.dead.iter().map(|&(_, reason)| reason).collect()
}

/// Scrolls and an anchor place the content; the perspective around them
/// applies to what they come to.
#[test]
fn perspective_applies_once_to_scrolled_and_anchored_content() {
    let mut world = World::default();
    let tilted = world.element(None, transformed(perspective()));
    let scrolls = |offset| Style {
        scroll: Some(offset),
        clip_contents: Some([0, 0, 90, 90]),
        ..Style::default()
    };
    let outer = world.element(Some(tilted), scrolls([0.0, 30.0]));
    let inner = world.element(Some(outer), scrolls([7.0, 0.0]));
    let scrolled = world.element(Some(inner), Style::default());
    let anchor = world.element(None, transformed(Mat4::from_rotation_z(1.0)));
    let anchored = Style {
        anchor: Some((anchor, [40.0, 20.0])),
        ..Style::default()
    };
    let anchored = world.element(Some(inner), anchored);
    let first = world.paint(scrolled, "scrolled", [20.0, 40.0, 10.0, 10.0]);
    let second = world.paint(anchored, "anchored", [0.0, 0.0, 10.0, 10.0]);
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "[scrolled anchored]");

    let origin = |command| drawn(&targets, command).state.placement.origin;
    assert_eq!(origin(first), Some([-7.0, -30.0]));
    assert_eq!(origin(second), Some([40.0, 20.0]));
    // From (13, 10) to (50, 30), clipped by the scrolls in the target.
    let raster = targets.targets[0].raster;
    assert_eq!(
        (raster.size, raster.translation),
        ([37, 20], [-13.0, -10.0])
    );
    let state = drawn(&targets, first).state;
    assert_eq!(
        (state.delta, state.scissor),
        ([-13.0, -10.0], Some([0, 0, 37, 20]))
    );

    let [composite] = composites(&targets.root)[..] else {
        panic!("one composite");
    };
    let corners = [[13.0, 30.0], [50.0, 30.0], [50.0, 10.0], [13.0, 10.0]];
    for (corner, [x, y]) in composite.quad.unwrap().into_iter().zip(corners) {
        let w = 1.0 + y * 0.01;
        let off = [corner[0] - x / w, corner[1] - y / w];
        assert!(off.iter().all(|off| off.abs() < 1e-4), "{corner:?}");
    }
}

#[test]
fn a_direct_translation_moves_the_target_inside_it() {
    for inner in [faded(0.5), transformed(Mat4::from_rotation_z(0.3))] {
        let composite = |shell: Option<Style>| {
            let mut world = World::default();
            let shell = shell.map(|shell| world.element(None, shell));
            let inner = world.element(shell, inner);
            world.paint(inner, "inner", HERE);
            let targets = world.targets(&VIEW);
            assert_eq!(world.outline(&targets), "[inner]");
            composites(&targets.root)[0].destination
        };
        let [x, y, width, height] = composite(None);
        let moved = composite(Some(moved_by(100.0, 50.0)));
        assert_eq!(moved, [x + 100.0, y + 50.0, width, height]);
    }
}

#[test]
fn only_commands_outside_the_target_are_left_out() {
    let mut world = World::default();
    let root = world.element(None, Style::default());
    let window = Style {
        clip_contents: Some([100, 100, 200, 200]),
        scroll: Some([0.0, 50.0]),
        ..Style::default()
    };
    let window = world.element(None, window);
    let scrolled = world.element(Some(window), Style::default());
    let far = [2000.0, 0.0, 10.0, 10.0];
    world.paint(root, "partly", [790.0, 0.0, 500.0, 10.0]);
    world.paint(root, "outside", far);
    let kept = world.paint(root, "kept", far);
    world.change(kept, |traits| traits.permits -= Permits::CULL);
    let unknown = world.paint(root, "unknown", far);
    world.change(unknown, |traits| traits.bounds = None);
    world.paint(scrolled, "scrolled in", [100.0, 320.0, 50.0, 50.0]);
    world.paint(scrolled, "scrolled out", [100.0, 80.0, 50.0, 50.0]);
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "partly kept unknown scrolled in");

    // There is no scissor for a clip outside the target, so even what may
    // not be culled has to go.
    let elsewhere = Style {
        clip_contents: Some([900, 0, 50, 50]),
        ..Style::default()
    };
    let elsewhere = world.element(None, elsewhere);
    let clipped = world.element(Some(elsewhere), Style::default());
    let clipped = world.paint(clipped, "clipped", HERE);
    world.change(clipped, |traits| traits.permits -= Permits::CULL);
    assert_eq!(world.targets(&VIEW).root, targets.root);
}

#[test]
fn a_target_nothing_shows_of_is_dead() {
    let die = |outer: Style, group: Style, bounds| {
        let mut world = World::default();
        let outer = world.element(None, outer);
        let group = world.element(Some(outer), group);
        let inner = world.element(Some(group), faded(0.5));
        world.paint(group, "own", bounds);
        world.paint(inner, "inner", bounds);
        world.paint(outer, "after", HERE);
        let targets = world.targets(&VIEW);
        assert_eq!(world.outline(&targets), "after");
        assert!(targets.targets.is_empty());
        reasons(&targets)
    };
    use DeadReason::*;
    let plain = Style::default();
    let edge_on = transformed(Mat4::from_cols(Vec4::X, Vec4::ZERO, Vec4::Z, Vec4::W));
    assert_eq!(die(plain, edge_on, HERE), [Receiver, NoPlace]);
    assert_eq!(die(plain, faded(0.0), HERE), [Receiver, Transparent]);
    let clipped = Style {
        clip_contents: Some([0, 0, 0, 0]),
        ..plain
    };
    assert_eq!(die(clipped, faded(0.5), HERE), [Receiver, Clipped]);
    let outside = [900.0, 0.0, 10.0, 10.0];
    assert_eq!(die(plain, faded(0.5), outside), [Receiver, Outside]);
    let nothing = [10.0, 10.0, 0.0, 10.0];
    assert_eq!(die(plain, faded(0.5), nothing), [Empty, Empty]);
}

/// A third of a pixel is no `f32`, so what was snapped to physical pixels
/// lies next to their edges once offsets are added up.
#[test]
fn rounding_at_the_edge_of_a_pixel_keeps_the_target() {
    let mut rounded = 0;
    for scale in [1.25, 1.5, 3.0] {
        for pixel in 0..2000 {
            let x = 100.0 / scale + pixel as f32 / scale;
            let raster = Raster::new([x, 0.0, 10.0 / scale, 1.0], scale);
            let raster = raster.unwrap_or_else(|| panic!("{x} at {scale}"));
            let start = raster.source[0];
            assert!((0.0..1.0 / scale).contains(&start), "{x} at {scale}");
            let off = x + raster.translation[0] - start;
            assert!(off.abs() * scale < 0.001, "{x} at {scale}");
            rounded += usize::from(off != 0.0);
        }
    }
    assert!(rounded > 0);
}

#[test]
fn a_large_target_holds_what_its_receiver_shows() {
    let mut world = World::default();
    let group = world.element(None, faded(0.5));
    world.paint(group, "long", [0.0, -20_000.0, 100.0, 40_000.0]);
    let targets = world.targets(&VIEW);
    let raster = targets.targets[0].raster;
    assert_eq!(
        (raster.size, raster.translation),
        ([100, 1024], [0.0, 256.0])
    );

    // The plane ends inside the view, so nothing tells what shows of it.
    // All of it is held, only coarser.
    let mut world = World::default();
    let mut vanishing = Mat4::IDENTITY;
    vanishing.x_axis.w = 0.01;
    let group = world.element(None, transformed(vanishing));
    world.paint(group, "long", [0.0, 0.0, 50.0, 40_000.0]);
    let raster = world.targets(&VIEW).targets[0].raster;
    assert!(raster.size[1] <= VIEW.max_texture_dimension);
    assert!(raster.scale < 0.21, "{}", raster.scale);
}

const ROUND: f32 = 5.0;

#[test]
fn masks_count_up_and_down_around_what_they_hold() {
    let draw = |radius| {
        let mut world = World::default();
        let outer = world.element(None, Style::default());
        let row = world.element(Some(outer), Style::default());
        let inner = world.element(Some(outer), Style::default());
        let group = world.element(Some(inner), faded(0.5));
        world.clip_children(outer, HERE, radius);
        world.clip_children(inner, HERE, radius);
        let one = world.paint(row, "one", HERE);
        // A target of its own starts from nothing.
        let two = world.paint(group, "two", HERE);
        let after = world.paint(outer, "after", HERE);
        let targets = world.targets(&VIEW);
        let states = [one, two, after].map(|command| {
            let state = drawn(&targets, command).state;
            (state.stencil, state.scissor)
        });
        let composite = composites(&targets.root)[0];
        assert_eq!(composite.scissor, Some([10, 10, 20, 20]));
        (world.outline(&targets), states, composite.stencil, targets)
    };
    let clipped = Some([10, 10, 20, 20]);
    let (outline, states, stencil, targets) = draw(ROUND);
    assert_eq!(outline, "( one ( [two] ) ) after");
    assert_eq!(states, [(1, clipped), (0, None), (0, None)]);
    assert_eq!(stencil, 2);
    let edges = targets.root.iter().filter_map(|entry| match entry {
        Entry::PushMask(mask) | Entry::PopMask(mask) => Some(mask.state.stencil),
        _ => None,
    });
    assert_eq!(edges.collect::<Vec<_>>(), [0, 1, 2, 1]);

    // Without round corners the scissor does.
    let (outline, states, stencil, _) = draw(0.0);
    assert_eq!(outline, "one [two] after");
    assert_eq!(states, [(0, clipped), (0, None), (0, None)]);
    assert_eq!(stencil, 0);
}

/// Like the rectangle it is, it holds the pixels with their centers inside.
#[test]
fn a_mask_starts_and_ends_at_the_nearest_pixel() {
    let mut world = World::default();
    let owner = world.element(None, Style::default());
    let inside = world.element(Some(owner), Style::default());
    world.clip_children(owner, [10.2, 10.3, 20.0, 20.0], 0.0);
    let inside = world.paint(inside, "inside", HERE);
    let view = View { scale: 2.0, ..VIEW };
    let scissor = drawn(&world.targets(&view), inside).state.scissor;
    assert_eq!(scissor, Some([20, 21, 40, 40]));

    // A third is no `f32`, and this edge comes out right of the center.
    let raster = Raster::new([0.0, 0.0, 200.0, 200.0], 1.5).unwrap();
    let edge = f32::from_bits((241.0_f32 / 3.0).to_bits() + 1);
    assert!(edge * 1.5 > 120.5);
    let pixels = raster.centers([edge, 10.0, 20.0, 10.0]);
    assert_eq!(pixels, ClipArea::Scissor([120, 15, 30, 15]));
}

#[test]
fn a_clip_that_replaces_those_around_it_leaves_their_masks() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let inner = world.element(Some(outer), Style::default());
    let row = world.element(Some(inner), Style::default());
    let freed = Style {
        clip_to_viewport: Some([0, 0, 200, 100]),
        ..Style::default()
    };
    let popup = world.element(Some(inner), freed);
    let content = world.element(Some(popup), Style::default());
    for owner in [outer, inner, popup] {
        world.clip_children(owner, HERE, ROUND);
    }
    world.paint(row, "row", HERE);
    let free = world.paint(popup, "popup", HERE);
    let held = world.paint(content, "content", HERE);
    world.paint(row, "later", HERE);
    let last = world.paint(popup, "last", HERE);
    let mut targets = world.targets(&VIEW);
    let outline = "( ( row ) ) popup ( content ) ( ( later ) ) last";
    assert_eq!(world.outline(&targets), outline);
    let stencils = [free, held, last].map(|it| drawn(&targets, it).state.stencil);
    assert_eq!(stencils, [0, 1, 0]);

    // Up to the outer mask they apply again.
    let clips = world.nodes.clips.values_mut();
    clips.for_each(|clip| clip.mask_scope = Some(outer));
    targets = world.targets(&VIEW);
    let outline = "( ( row ) popup ( content ) ( later ) last )";
    assert_eq!(world.outline(&targets), outline);
    assert_eq!(drawn(&targets, held).state.stencil, 2);
}

/// The group's own mask does not keep all of the group in one target.
#[test]
fn what_leaves_the_masks_of_a_group_leaves_those_around_it() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let group = world.element(Some(outer), faded(0.5));
    let row = world.element(Some(group), Style::default());
    let freed = Style {
        clip_to_viewport: Some([0, 0, 200, 100]),
        ..Style::default()
    };
    let popup = world.element(Some(group), freed);
    world.clip_children(outer, HERE, ROUND);
    world.clip_children(group, HERE, ROUND);
    for (owner, name) in [(row, "row"), (popup, "popup"), (row, "later")] {
        world.paint(owner, name, HERE);
    }
    let targets = world.targets(&VIEW);
    let outline = "( [( row )] ) [popup] ( [( later )] )";
    assert_eq!(world.outline(&targets), outline);
}

/// It leaves the mask, and what is in it hangs from something inside.
#[test]
fn a_group_outside_of_a_mask_can_hold_what_is_inside_of_it() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let freed = Style {
        clip_to_viewport: Some([0, 0, 200, 100]),
        ..Style::default()
    };
    let group = Style {
        opacity: Some(0.5),
        ..freed
    };
    let group = world.element(Some(outer), group);
    let hanging = world.element(Some(group), freed);
    world.clip_children(outer, HERE, ROUND);
    let clips = world.nodes.clips.values_mut();
    let hanging_clip = clips.filter(|clip| clip.owner == hanging);
    hanging_clip.for_each(|clip| clip.mask_scope = Some(outer));
    for (owner, name) in [(group, "free"), (hanging, "held"), (group, "later")] {
        world.paint(owner, name, HERE);
    }
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "[free] ( [held] ) [later]");
}

/// Both composite under the clip that is fixed to the viewport, and only one
/// of them outside of the mask.
#[test]
fn what_is_fixed_to_the_viewport_splits_where_its_masks_change() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let group = world.element(Some(outer), moved_by(1.5, 0.0));
    let freed = Style {
        clip_to_viewport: Some([0, 0, 200, 100]),
        ..Style::default()
    };
    let fixed = world.element(Some(group), freed);
    let hanging = world.element(Some(fixed), freed);
    let ids = [fixed, hanging].map(|owner| ClipNodeId {
        owner,
        role: ClipNodeRole::SelfClip,
    });
    let clip = world.nodes.clips.get_mut(&ids[1]).unwrap();
    clip.parent = Some(ids[0]);
    clip.behavior = ClipBehavior::Replace;
    clip.mask_scope = Some(outer);
    world.clip_children(outer, HERE, ROUND);
    world.paint(fixed, "free", HERE);
    world.paint(hanging, "held", HERE);
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "[free] ( [held] )");
}

/// What is kept of the last list can be past the end of it.
#[test]
fn a_kept_item_without_entries_can_be_in_an_empty_mask() {
    let mut world = World::default();
    let owner = world.element(None, Style::default());
    let inside = world.element(Some(owner), Style::default());
    let after = world.element(None, Style::default());
    world.clip_children(owner, HERE, ROUND);
    world.paint(inside, "unseen", [900.0, 0.0, 10.0, 10.0]);
    let last = world.paint(after, "after", [900.0, 0.0, 10.0, 10.0]);
    assert!(world.targets(&VIEW).root.is_empty());
    world.change(last, |_| ());
    assert!(world.targets(&VIEW).root.is_empty());
}

#[test]
fn a_mask_outside_the_target_hides_what_it_holds() {
    let mut world = World::default();
    let outer = world.element(None, Style::default());
    let row = world.element(Some(outer), Style::default());
    let group = world.element(Some(outer), faded(0.5));
    world.clip_children(outer, [900.0, 0.0, 10.0, 10.0], ROUND);
    let kept = world.paint(row, "kept", HERE);
    world.change(kept, |traits| traits.permits -= Permits::CULL);
    world.paint(group, "group", HERE);
    world.paint(outer, "after", HERE);
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "after");
    assert_eq!(reasons(&targets), [DeadReason::Masked]);
}

#[test]
fn masks_past_the_last_stencil_value_go_into_a_layer() {
    let mut world = World::default();
    let mut owner = None;
    for _ in 0..256 {
        let inner = world.element(owner, Style::default());
        world.clip_children(inner, HERE, ROUND);
        owner = Some(inner);
    }
    let deep = world.element(owner, Style::default());
    world.paint(deep, "deep", HERE);
    let targets = world.targets(&VIEW);
    let outline = world.outline(&targets);
    assert!(outline.contains("( <( deep )> )"), "{outline}");
    let layer = targets.root.iter().find_map(|entry| match entry {
        Entry::Layer(layer) => Some(layer),
        _ => None,
    });
    let layer = layer.unwrap();
    assert_eq!(
        (layer.stencil, layer.scissor),
        (255, Some([10, 10, 20, 20]))
    );
    let [Entry::PushMask(first), Entry::Draw(deep), Entry::PopMask(_)] = layer.entries[..] else {
        panic!("{:?}", layer.entries);
    };
    assert_eq!((first.state.stencil, deep.state.stencil), (0, 1));
}

/// The clip is around the transform, so it does not move with what is inside.
/// It leaves only what the transform moves into it.
#[test]
fn a_clip_around_a_transform_shows_what_moves_into_it() {
    let mut world = World::default();
    let clips = Style {
        clip_contents: Some([0, 0, 50, 50]),
        ..Style::default()
    };
    let outer = world.element(None, clips);
    let moved = world.element(Some(outer), moved_by(-100.0, 0.0));
    let group = world.element(Some(moved), faded(0.5));
    let unknown = world.paint(group, "unknown", HERE);
    world.change(unknown, |traits| traits.bounds = None);
    let targets = world.targets(&VIEW);
    assert_eq!(world.outline(&targets), "[[unknown]]");
    let steps: Vec<_> = targets
        .targets
        .iter()
        .map(|t| t.raster.translation)
        .collect();
    assert_eq!(steps, [[-100.0, 0.0]; 2]);
}

/// Room for more colors than sRGB has goes to the targets that show some, and
/// to those that show these.
#[test]
fn only_targets_that_show_wide_colors_get_the_extended_format() {
    use wgpu::TextureFormat::{Rgba8UnormSrgb as USUAL, Rgba16Float as EXTENDED};
    let mut world = World::default();
    let outer = world.element(None, faded(0.5));
    let inner = world.element(Some(outer), faded(0.5));
    let other = world.element(None, faded(0.5));
    let bare = world.element(None, Style::default());
    let out_of_view = world.paint(bare, "out of view", [-900.0, 0.0, 10.0, 10.0]);
    world.change(out_of_view, |traits| traits.exceeds_srgb = true);
    let mut shown = None;
    for (owner, name) in [(outer, "outer"), (inner, "inner"), (other, "other")] {
        shown = shown.or((owner == inner).then(|| world.paint(owner, "wide", HERE)));
        world.paint(owner, name, HERE);
        world.paint(owner, "more", HERE);
    }

    let formats = |world: &mut World| {
        let targets = world.targets(&VIEW);
        assert_eq!(targets.targets.len(), 3);
        let wide = WideTargets::of(&world.scene, &targets);
        let root = wide.root;
        let formats = TargetFormats::new(USUAL, USUAL, Some(EXTENDED), wide);
        let of = |name: &str| {
            let shows = |entry: &Entry| match entry {
                Entry::Draw(draw) => world.scene.command(draw.command).unwrap().params == name,
                _ => false,
            };
            let mut all = targets.targets.iter();
            formats.of(all.position(|it| it.entries.iter().any(shows)).unwrap())
        };
        (root, ["outer", "inner", "other"].map(of))
    };
    assert_eq!(formats(&mut world), (false, [USUAL; 3]));
    world.change(shown.unwrap(), |traits| traits.exceeds_srgb = true);
    assert_eq!(formats(&mut world), (true, [EXTENDED, EXTENDED, USUAL]));
}
