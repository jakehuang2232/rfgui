//! Cutting the paint order into sections.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::path::{Layer, Paths};
use super::{
    Decision, ExcludeReason, Excluded, IsolateReason, Isolation, LayerGroup, Run, Section,
    SectionItem, SectionKey,
};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::groups::{GroupRefs, SnapNodeId};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, OrderItem, Scene, SegmentId};

/// A segment's own part in the cut.
struct Intake {
    path: Rc<[Layer]>,
    snap: Option<SnapNodeId>,
    placement: SegmentPlacement,
    host_delta: [f32; 2],
    clip: Option<ClipNodeId>,
    root_replace: Option<ClipNodeId>,
}

pub(super) fn cut<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &mut Resolver<'_, P>,
    view: &View,
) -> Isolation {
    let runs = runs(scene);
    let mut paths = Paths::new(scene.snap_chain(), view.host_offset);
    // Every segment is checked before any is used, so that a broken one is
    // left out as a whole.
    let mut segments = FxHashMap::<SegmentId, Result<Intake, ExcludeReason>>::default();
    for (segment, commands) in &runs {
        let intake = segments.entry(*segment).or_insert_with(|| {
            let groups = scene.groups(*segment).unwrap_or_default();
            intake(resolver, &mut paths, view, &groups)
        });
        if let Ok(checked) = intake
            && let Some(reason) = unplaceable(scene, checked.placement, commands)
        {
            *intake = Err(reason);
        }
    }

    let mut cut = Cut::default();
    let mut reported = FxHashSet::default();
    for (segment, commands) in runs {
        match segments.get(&segment) {
            Some(Ok(intake)) => cut.add(&mut paths, intake, segment, commands),
            Some(&Err(reason)) if reported.insert(segment) => {
                cut.isolation.excluded.push(Excluded { segment, reason });
            }
            _ => {}
        }
    }
    cut.isolation
}

/// The commands in paint order, with the segment each stretch belongs to.
fn runs<C>(scene: &Scene<C>) -> Vec<(SegmentId, Vec<CommandId>)> {
    let mut runs = Vec::<(SegmentId, Vec<CommandId>)>::new();
    for item in scene.paint_order() {
        let (OrderItem::Command(command), Some(segment)) = (item, scene.parent(item)) else {
            continue;
        };
        match runs.last_mut() {
            Some((last, commands)) if *last == segment => commands.push(command),
            _ => runs.push((segment, vec![command])),
        }
    }
    runs
}

fn intake<P: PropertySource>(
    resolver: &mut Resolver<'_, P>,
    paths: &mut Paths<'_>,
    view: &View,
    groups: &GroupRefs,
) -> Result<Intake, ExcludeReason> {
    let path = paths.path(resolver, groups)?;
    // The whole chain, although a target may use only the end of it.
    resolver.folded_clip(groups.clip)?;
    Ok(Intake {
        snap: groups.snap,
        placement: resolver.placement(groups)?,
        host_delta: resolver.host_delta(groups.snap, view.host_offset)?,
        clip: groups.clip,
        root_replace: if path.is_empty() {
            None
        } else {
            resolver.root_replace(groups.clip)?
        },
        path,
    })
}

fn unplaceable<C>(
    scene: &Scene<C>,
    placement: SegmentPlacement,
    commands: &[CommandId],
) -> Option<ExcludeReason> {
    let lost = commands.iter().find(|&&id| {
        let bounds = scene.command(id).and_then(|command| command.traits.bounds);
        bounds.is_some_and(|b| placement.apply([b.x, b.y, b.width, b.height]).is_none())
    });
    lost.map(|&id| ExcludeReason::Bounds(id))
}

#[derive(Default)]
struct Cut {
    isolation: Isolation,
    /// The sections around the last run, outermost first.
    open: Vec<usize>,
    /// How many sections of each group there are so far.
    opened: FxHashMap<LayerGroup, usize>,
    ordinals: FxHashMap<(LayerGroup, Option<ClipNodeId>), u32>,
}

impl Cut {
    fn add(
        &mut self,
        paths: &mut Paths<'_>,
        intake: &Intake,
        segment: SegmentId,
        commands: Vec<CommandId>,
    ) {
        for (depth, layer) in intake.path.iter().enumerate() {
            let open = self.open.get(depth);
            let open = open.map(|&index| self.isolation.sections[index].key);
            let open = open.filter(|key| key.group == layer.group);
            let closed_before = {
                let opened = self.opened.get(&layer.group).copied().unwrap_or(0);
                opened > usize::from(open.is_some())
            };
            let owner = layer.group.owner();
            // Content under such a clip cannot composite with the rest when
            // the rest is clipped, or when it is painted elsewhere: outside
            // a mask the rest is inside of, for one.
            let escape = intake.root_replace.filter(|replace| {
                (layer.clip.is_some() || closed_before)
                    && paths.is_inside(intake.snap, replace.owner, owner)
            });
            if open.is_none_or(|key| key.escape != escape) {
                self.open.truncate(depth);
                self.open(layer, escape);
            }
        }
        self.open.truncate(intake.path.len());

        let index = self.isolation.runs.len();
        self.isolation.runs.push(Run {
            segment,
            commands,
            placement: intake.placement,
            host_delta: intake.host_delta,
            clip: intake.clip,
        });
        self.push(SectionItem::Run(index));
    }

    fn open(&mut self, layer: &Layer, escape: Option<ClipNodeId>) {
        let ordinal = self.ordinals.entry((layer.group, escape)).or_default();
        let key = SectionKey {
            group: layer.group,
            escape,
            ordinal: *ordinal,
        };
        *ordinal += 1;
        *self.opened.entry(layer.group).or_default() += 1;
        let index = self.isolation.sections.len();
        self.isolation.sections.push(Section {
            key,
            parent: self.open.last().copied(),
            boundary: escape.or(layer.clip),
            effect: layer.effect,
            host_delta: layer.host_delta,
            items: Vec::new(),
            decision: Decision::Isolate(IsolateReason::Policy),
        });
        self.push(SectionItem::Section(index));
        self.open.push(index);
    }

    /// Adds to the innermost open section.
    fn push(&mut self, item: SectionItem) {
        let items = match self.open.last() {
            Some(&index) => &mut self.isolation.sections[index].items,
            None => &mut self.isolation.items,
        };
        items.push(item);
    }
}
