//! Direct or isolated, for every section.

use super::policy;
use super::{
    Decision, IsolateReason, Isolation, LoneCommand, Run, Section, SectionEffect, SectionItem,
};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::transform::TransformClass;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, Scene};
use crate::view::frame_graph::schedule::command::EffectSet;

/// What a section draws once the direct sections in it are dissolved.
#[derive(Clone, Copy)]
struct Content {
    /// Every command, and an isolated section as the one that composites it.
    commands: usize,
    /// What all of them can apply by themselves.
    absorbs: EffectSet,
}

pub(super) fn decide<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &Resolver<'_, P>,
    view: &View,
    isolation: &mut Isolation,
    fades_exactly: impl Fn(LoneCommand<'_, C>) -> bool,
) {
    let Isolation { sections, runs, .. } = isolation;
    let clips_contents = |section: &Section| resolver.clips_contents(section.key.group.owner());
    let around: Vec<_> = (0..sections.len())
        .map(|index| policy::moves_only(sections, index, clips_contents))
        .collect();
    let mut contents = vec![Content::NONE; sections.len()];
    // What is inside a section comes after it.
    for index in (0..sections.len()).rev() {
        let section = &sections[index];
        let content = Content::of(scene, section, sections, runs, &contents);
        // Of translations directly inside each other only the innermost
        // moves what it holds. The others keep their targets.
        let moves = || around[index].is_some_and(|inner| around[inner].is_none());
        let fades = || {
            lone_command(scene, view, section, runs).is_some_and(|(run, command)| {
                policy::fades_directly(section, run, command, &fades_exactly)
            })
        };
        let looks = looks_behind(scene, section, sections, runs, content.absorbs);
        let decision = if looks == Looks::PastOther {
            Decision::Isolate(IsolateReason::HidesBehind)
        } else if !content.absorbs.contains(needed(section.effect)) {
            Decision::Isolate(IsolateReason::NotAbsorbed)
        } else {
            match section.effect {
                SectionEffect::Opacity(_) if content.commands > 1 => {
                    Decision::Isolate(IsolateReason::MayOverlap)
                }
                SectionEffect::Opacity(_) if fades() => Decision::Direct,
                SectionEffect::Transform { .. } if moves() => Decision::Direct,
                _ => Decision::Isolate(IsolateReason::Policy),
            }
        };
        contents[index] = content;
        sections[index].decision = decision;
        sections[index].looks_behind = looks == Looks::PastOwn;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Looks {
    Inside,
    /// An element looks past the section, which is one of its own.
    PastOwn,
    /// An element would, if the section was drawn directly.
    PastOther,
}

fn looks_behind<C>(
    scene: &Scene<C>,
    section: &Section,
    sections: &[Section],
    runs: &[Run],
    absorbs: EffectSet,
) -> Looks {
    let owner = section.key.group.owner();
    let mut looks = Looks::Inside;
    for item in &section.items {
        match *item {
            SectionItem::Section(inner) => {
                let inner = &sections[inner];
                if inner.looks_behind && inner.key.group.owner() != owner {
                    return Looks::PastOther;
                }
                if inner.looks_behind {
                    looks = Looks::PastOwn;
                }
            }
            // What looks behind moves with no group.
            SectionItem::Run(_) if absorbs.contains(EffectSet::TRANSLATE) => {}
            SectionItem::Run(run) => {
                let mut commands = runs[run].commands.iter();
                if commands.any(|&id| {
                    let command = scene.command(id);
                    command.is_some_and(|command| command.traits.backdrop_of == Some(owner))
                }) {
                    looks = Looks::PastOwn;
                }
            }
        }
    }
    looks
}

fn needed(effect: SectionEffect) -> EffectSet {
    match effect {
        SectionEffect::Opacity(_) => EffectSet::OPACITY,
        SectionEffect::Transform { class, .. } => match class {
            TransformClass::Translation => EffectSet::TRANSLATE,
            TransformClass::Affine => EffectSet::AFFINE,
            TransformClass::Projective => EffectSet::PROJECTIVE,
        },
    }
}

impl Content {
    const NONE: Self = Self {
        commands: 0,
        absorbs: EffectSet::all(),
    };

    /// `contents` holds what is known of the sections inside `section`.
    fn of<C>(
        scene: &Scene<C>,
        section: &Section,
        sections: &[Section],
        runs: &[Run],
        contents: &[Self],
    ) -> Self {
        let mut content = Self::NONE;
        for item in &section.items {
            match *item {
                SectionItem::Run(run) => {
                    let commands = &runs[run].commands;
                    content.commands += commands.len();
                    content.absorbs &= absorbed_by_all(scene, commands);
                }
                SectionItem::Section(inner) => match sections[inner].decision {
                    // A texture can be drawn with any effect.
                    Decision::Isolate(_) => content.commands += 1,
                    Decision::Direct => {
                        content.commands += contents[inner].commands;
                        content.absorbs &= contents[inner].absorbs;
                    }
                },
            }
        }
        content
    }
}

fn absorbed_by_all<C>(scene: &Scene<C>, commands: &[CommandId]) -> EffectSet {
    let commands = commands.iter().filter_map(|&id| scene.command(id));
    commands.fold(EffectSet::all(), |all, command| {
        all & command.traits.absorbs
    })
}

fn lone_command<'a, C>(
    scene: &'a Scene<C>,
    view: &View,
    section: &Section,
    runs: &'a [Run],
) -> Option<(&'a Run, LoneCommand<'a, C>)> {
    let &[SectionItem::Run(run)] = section.items.as_slice() else {
        return None;
    };
    let run = &runs[run];
    let &[command] = &run.commands[..] else {
        return None;
    };
    let command = scene.command(command)?;
    let bounds = command.traits.bounds?;
    let lone = LoneCommand {
        command,
        placement: run.placement,
        bounds: run
            .placement
            .apply([bounds.x, bounds.y, bounds.width, bounds.height])?,
        view: *view,
    };
    Some((run, lone))
}
