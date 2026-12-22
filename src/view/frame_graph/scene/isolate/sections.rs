//! Cutting the paint order into sections.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SecondaryMap;

use super::path::{Layer, Paths};
use super::{
    Decision, ExcludeReason, Excluded, IsolateReason, Isolation, LayerGroup, Run, Section,
    SectionItem, SectionKey,
};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::dependents::Reach;
use crate::view::frame_graph::scene::groups::{GroupRefs, SnapNodeId};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, OrderItem, Scene, SegmentId};

/// The paint order by segment, and what is known of each of them.
#[derive(Default)]
pub(super) struct Segments {
    /// The commands in paint order, with the segment each stretch belongs to.
    runs: Vec<(SegmentId, Rc<[CommandId]>)>,
    /// Of the segments with commands. What a frame reaches leaves.
    checked: SecondaryMap<SegmentId, Checked>,
    passes: u64,
}

struct Checked {
    intake: Result<Intake, ExcludeReason>,
    /// A command that lands nowhere.
    lost: Option<ExcludeReason>,
    /// The pass that looked at the segment last, and what it found.
    pass: u64,
    is_changed: bool,
}

/// A segment's own part in the cut.
struct Intake {
    path: Rc<[Layer]>,
    snap: Option<SnapNodeId>,
    placement: SegmentPlacement,
    host_delta: [f32; 2],
    clip: Option<ClipNodeId>,
    root_replace: Option<ClipNodeId>,
}

impl Checked {
    /// Every segment is checked before any is used, so that a broken one is
    /// left out as a whole.
    fn usable(&self) -> Result<&Intake, ExcludeReason> {
        let intake = self.intake.as_ref().map_err(|reason| *reason)?;
        self.lost.map_or(Ok(intake), Err)
    }
}

impl Segments {
    pub(super) fn forget(&mut self, reach: &Reach) {
        match reach {
            Reach::Everything => self.checked.clear(),
            Reach::Segments(segments) => {
                for &segment in segments {
                    self.checked.remove(segment);
                }
            }
        }
    }

    pub(super) fn reorder<C>(&mut self, scene: &Scene<C>) {
        self.runs = runs(scene);
    }

    /// Whether anything of the segment can be in a section.
    pub(super) fn is_grouped(&self, segment: SegmentId) -> bool {
        let intake = self.checked.get(segment).map(|checked| &checked.intake);
        !matches!(intake, Some(Ok(intake)) if intake.path.is_empty())
    }

    /// By run, whether it is one of these segments'.
    pub(super) fn runs_of(&self, segments: &FxHashSet<SegmentId>) -> Vec<bool> {
        let used = self.used();
        used.map(|(segment, _)| segments.contains(&segment))
            .collect()
    }

    /// Derives what is missing, and looks again at the segments whose
    /// commands were `updated`, or at all when the order `is_new`.
    pub(super) fn check<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        resolver: &mut Resolver<'_, P>,
        view: &View,
        updated: &FxHashSet<SegmentId>,
        is_new: bool,
    ) {
        self.passes += 1;
        let pass = self.passes;
        let mut paths = Paths::new(scene.snap_chain(), view.host_offset);
        for (segment, commands) in &self.runs {
            let segment = *segment;
            if !self.checked.contains_key(segment) {
                let groups = scene.groups(segment).unwrap_or_default();
                let checked = Checked {
                    intake: intake(resolver, &mut paths, view, &groups),
                    lost: None,
                    pass,
                    is_changed: true,
                };
                self.checked.insert(segment, checked);
            }
            let Some(checked) = self.checked.get_mut(segment) else {
                continue;
            };
            if checked.pass != pass {
                checked.pass = pass;
                checked.is_changed = is_new || updated.contains(&segment);
                if checked.is_changed {
                    checked.lost = None;
                }
            }
            if checked.is_changed
                && checked.lost.is_none()
                && let Ok(intake) = &checked.intake
            {
                checked.lost = unplaceable(scene, intake.placement, commands);
            }
        }
    }

    /// By run, whether its segment changed in the last pass.
    pub(super) fn changed(&self) -> Vec<bool> {
        self.used().map(|(_, checked)| checked.is_changed).collect()
    }

    /// The runs of segments that are not left out.
    fn used(&self) -> impl Iterator<Item = (SegmentId, &Checked)> {
        self.runs.iter().filter_map(|&(segment, _)| {
            let checked = self.checked.get(segment)?;
            checked.usable().ok()?;
            Some((segment, checked))
        })
    }

    pub(super) fn cut<C>(&self, scene: &Scene<C>, view: &View) -> Isolation {
        let mut paths = Paths::new(scene.snap_chain(), view.host_offset);
        let mut cut = Cut::default();
        let mut reported = FxHashSet::default();
        for (segment, commands) in &self.runs {
            let segment = *segment;
            match self.checked.get(segment).map(Checked::usable) {
                Some(Ok(intake)) => cut.add(&mut paths, intake, segment, Rc::clone(commands)),
                Some(Err(reason)) if reported.insert(segment) => {
                    cut.isolation.excluded.push(Excluded { segment, reason });
                }
                _ => {}
            }
        }
        cut.isolation
    }
}

fn runs<C>(scene: &Scene<C>) -> Vec<(SegmentId, Rc<[CommandId]>)> {
    let mut runs = Vec::new();
    let mut last = None;
    let mut commands = Vec::new();
    for item in scene.paint_order() {
        let (OrderItem::Command(command), Some(segment)) = (item, scene.parent(item)) else {
            continue;
        };
        if last != Some(segment)
            && let Some(done) = last.replace(segment)
        {
            runs.push((done, commands.as_slice().into()));
            commands.clear();
        }
        commands.push(command);
    }
    if let Some(last) = last {
        runs.push((last, commands.into()));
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
        commands: Rc<[CommandId]>,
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
