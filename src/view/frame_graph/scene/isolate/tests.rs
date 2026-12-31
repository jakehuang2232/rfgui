use super::*;
use crate::view::compositor::property_tree::ClipNodeRole;
use crate::view::frame_graph::scene::tests::world::{Style, VIEW, World, faded, moved_by};
use crate::view::frame_graph::schedule::command::EffectSet;

const HERE: [f32; 4] = [10.0, 10.0, 20.0, 20.0];
const APART: [f32; 4] = [100.0, 10.0, 20.0, 20.0];

fn decisions(isolation: &Isolation) -> Vec<Decision> {
    let sections = isolation.sections.iter();
    sections.map(|section| section.decision).collect()
}

fn effect(owner: NodeKey) -> LayerGroup {
    LayerGroup::Effect(EffectNodeId(owner))
}

fn transform(owner: NodeKey) -> LayerGroup {
    LayerGroup::Transform(TransformNodeId(owner))
}

#[test]
fn an_owners_transform_is_outside_its_effect_and_inside_its_parents() {
    let mut world = World::default();
    let both = Style {
        opacity: Some(0.5),
        ..moved_by(5.0, 0.0)
    };
    let outer = world.element(None, both);
    let inner = world.element(Some(outer), both);
    world.paint(inner, "inner", HERE);
    let isolation = world.isolation(&VIEW);
    let groups: Vec<_> = isolation.sections.iter().map(|s| s.key.group).collect();
    let expected = [
        transform(outer),
        effect(outer),
        transform(inner),
        effect(inner),
    ];
    assert_eq!(groups, expected);
    let parents: Vec<_> = isolation.sections.iter().map(|s| s.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(1), Some(2)]);
}

#[test]
fn an_opacity_of_one_changes_nothing() {
    let mut world = World::default();
    let visible = world.element(None, faded(1.0));
    let moved = world.element(Some(visible), moved_by(5.0, 0.0));
    let half = world.element(Some(moved), faded(0.5));
    world.paint(visible, "outside", HERE);
    world.paint(half, "inside", HERE);
    let isolation = world.isolation(&VIEW);
    assert_eq!(isolation.sections[0].key.group, transform(moved));
    // As if the effect were not there, the translation holds nothing but the
    // other group.
    let isolated = Decision::Isolate(IsolateReason::Policy);
    assert_eq!(decisions(&isolation), [Decision::Direct, isolated]);
}

#[test]
fn a_group_painted_around_something_else_has_two_sections() {
    let mut world = World::default();
    let group = world.element(None, faded(0.5));
    let other = world.element(None, Style::default());
    world.paint(group, "below", HERE);
    // It paints nothing, so it interrupts nothing.
    world.segment(other);
    world.paint(group, "below too", HERE);
    world.paint(other, "between", HERE);
    world.paint(group, "above", HERE);
    let (isolation, targets) = world.run(&VIEW);
    let ordinals: Vec<_> = isolation.sections.iter().map(|s| s.key.ordinal).collect();
    assert_eq!(ordinals, [0, 1]);
    assert_eq!(world.outline(&targets), "[below below too] between [above]");
}

#[test]
fn only_a_lone_fill_that_fades_exactly_is_drawn_directly() {
    let decide = |bounds: &[[f32; 4]], name, change: fn(&mut World, CommandId)| {
        let mut world = World::default();
        let group = world.element(None, faded(0.5));
        for &bounds in bounds {
            let command = world.paint(group, name, bounds);
            change(&mut world, command);
        }
        decisions(&world.isolation(&VIEW))[0]
    };
    let same: fn(&mut World, CommandId) = |_, _| {};
    assert_eq!(decide(&[HERE], "solid", same), Decision::Direct);
    let policy = Decision::Isolate(IsolateReason::Policy);
    assert_eq!(decide(&[HERE], "rounded", same), policy);
    // Whether two of them overlap is not looked at yet.
    let overlap = Decision::Isolate(IsolateReason::MayOverlap);
    assert_eq!(decide(&[HERE, HERE], "solid", same), overlap);
    assert_eq!(decide(&[HERE, APART], "solid", same), overlap);
    // Overlapping glyphs.
    let text: fn(&mut World, CommandId) = |world, command| {
        world.change(command, |traits| traits.absorbs -= EffectSet::OPACITY);
    };
    let not_absorbed = Decision::Isolate(IsolateReason::NotAbsorbed);
    assert_eq!(decide(&[HERE], "solid", text), not_absorbed);
    assert_eq!(decide(&[HERE, APART], "solid", text), not_absorbed);
}

#[test]
fn a_translation_around_one_target_is_drawn_directly() {
    let isolated = Decision::Isolate(IsolateReason::Policy);
    let around = |shells: &[Style], inner: Style, paints: bool| {
        let mut world = World::default();
        let mut parent = None;
        for &shell in shells {
            parent = Some(world.element(parent, shell));
        }
        if paints {
            world.paint(parent.unwrap(), "own", HERE);
        }
        let inner = world.element(parent, inner);
        world.paint(inner, "inner", HERE);
        let mut decisions = decisions(&world.isolation(&VIEW));
        decisions.truncate(shells.len());
        decisions
    };
    let shell = moved_by(5.0, 0.0);
    assert_eq!(around(&[shell], faded(0.5), false), [Decision::Direct]);
    assert_eq!(around(&[shell], faded(0.5), true), [isolated]);
    // Of several only the innermost.
    assert_eq!(
        around(&[shell, shell, shell], faded(0.5), false),
        [isolated, isolated, Decision::Direct]
    );
    let clipped = Style {
        clip_contents: Some([0, 0, 50, 50]),
        ..shell
    };
    assert_eq!(around(&[clipped], faded(0.5), false), [isolated]);
    let clips_inside = Style {
        clip_contents: Some([0, 0, 50, 50]),
        ..faded(0.5)
    };
    assert_eq!(around(&[shell], clips_inside, false), [isolated]);
}

#[test]
fn an_element_sees_past_its_own_groups_and_no_others() {
    let sections = |shell: Option<Style>, inner: Style| {
        let mut world = World::default();
        let shell = shell.map(|shell| world.element(None, shell));
        let glass = world.element(shell, inner);
        let command = world.paint(glass, "glass", HERE);
        world.change(command, |traits| {
            traits.backdrop_of = Some(glass);
            traits.absorbs = EffectSet::RECT_CLIP;
        });
        let sections = world.isolation(&VIEW).sections;
        let sections = sections.iter().map(|it| (it.decision, it.looks_behind));
        sections.collect::<Vec<_>>()
    };
    let shell = moved_by(5.0, 0.0);
    let fades = (Decision::Isolate(IsolateReason::NotAbsorbed), true);
    let hides = (Decision::Isolate(IsolateReason::HidesBehind), false);
    assert_eq!(sections(Some(shell), faded(0.5)), [hides, fades]);
    let both = Style {
        opacity: faded(0.5).opacity,
        ..shell
    };
    assert_eq!(sections(None, both), [(Decision::Direct, true), fades]);
}

#[test]
fn content_no_ancestor_clips_leaves_the_group_that_is_clipped() {
    let sections = |clip_contents| {
        let mut world = World::default();
        let clips = Style {
            clip_contents,
            ..Style::default()
        };
        let outer = world.element(None, clips);
        let group = world.element(Some(outer), faded(0.5));
        let fixed = Style {
            clip_to_viewport: Some([0, 0, 300, 300]),
            ..Style::default()
        };
        let fixed = world.element(Some(group), fixed);
        world.paint(group, "below", HERE);
        world.paint(fixed, "fixed", HERE);
        world.paint(group, "above", HERE);
        let isolation = world.isolation(&VIEW);
        let clip = |owner, role| Some(ClipNodeId { owner, role });
        let sections = isolation.sections.iter();
        let sections: Vec<_> = sections
            .map(|s| (s.key.escape, s.key.ordinal, s.boundary))
            .collect();
        let outer = clip(outer, ClipNodeRole::ContentsClip);
        (sections, outer, clip(fixed, ClipNodeRole::SelfClip))
    };
    let (found, outer, fixed) = sections(Some([0, 0, 50, 50]));
    let escape = fixed.map(Escape::Viewport);
    let expected = [(None, 0, outer), (escape, 0, fixed), (None, 1, outer)];
    assert_eq!(found, expected);
    // Nothing to escape from, so everything composites together.
    let (found, ..) = sections(None);
    assert_eq!(found, [(None, 0, None)]);
}

/// Inside of the transform the clip would move.
#[test]
fn content_fixed_to_the_viewport_leaves_a_transform_with_what_is_inside_it() {
    let mut world = World::default();
    let moved = world.element(None, moved_by(-20.0, 0.0));
    let group = world.element(Some(moved), faded(0.5));
    let fixed = Style {
        clip_to_viewport: Some([0, 0, 300, 300]),
        ..Style::default()
    };
    let fixed = world.element(Some(group), fixed);
    world.paint(fixed, "fixed", HERE);
    let isolation = world.isolation(&VIEW);
    let clip = ClipNodeId {
        owner: fixed,
        role: ClipNodeRole::SelfClip,
    };
    let boundaries: Vec<_> = isolation.sections.iter().map(|s| s.boundary).collect();
    assert_eq!(boundaries, [Some(clip); 2]);
}

#[test]
fn a_broken_node_excludes_only_what_depends_on_it() {
    let mut world = World::default();
    let broken = world.element(None, faded(0.5));
    let inside = world.element(Some(broken), Style::default());
    let elsewhere = world.element(None, faded(0.5));
    let lost = world.element(None, Style::default());
    world.paint(broken, "broken", HERE);
    world.paint(elsewhere, "elsewhere", HERE);
    world.paint(inside, "inside", HERE);
    let nowhere = world.paint(lost, "lost", [f32::MAX, 0.0, f32::MAX, 1.0]);
    let id = EffectNodeId(broken);
    world.nodes.effects.remove(&id);
    let (isolation, targets) = world.run(&VIEW);
    let missing = ExcludeReason::Unresolved(ResolveError::Missing(id.into()));
    let reasons: Vec<_> = isolation.excluded.iter().map(|e| e.reason).collect();
    assert_eq!(reasons, [missing, missing, ExcludeReason::Bounds(nowhere)]);
    assert_eq!(world.outline(&targets), "[elsewhere]");
}
