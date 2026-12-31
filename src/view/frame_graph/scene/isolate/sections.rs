//! Cutting the paint order into sections.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SecondaryMap;
use slotmap::secondary::Entry;

use super::path::{Escaped, Layer, Paths};
use super::{
    Decision, Escape, ExcludeReason, Excluded, IsolateReason, Isolation, LayerGroup, Masks, Run,
    Section, SectionEffect, SectionItem, SectionKey,
};
use crate::view::compositor::property_tree::{ClipNodeId, SnapNodeId};
use crate::view::frame_graph::scene::dependents::Reach;
use crate::view::frame_graph::scene::groups::GroupRefs;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, OrderItem, Scene, SegmentId};

/// The paint order by segment, and what is known of each of them.
#[derive(Default)]
pub(super) struct Segments {
    /// The commands in paint order, with the segment each stretch belongs to.
    runs: Vec<(SegmentId, Rc<[CommandId]>)>,
    /// Of the segments with commands.
    checked: SecondaryMap<SegmentId, Checked>,
    passes: u64,
}

struct Checked {
    /// A frame reached it since.
    is_stale: bool,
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
    nearest_replace: Option<ClipNodeId>,
    escaped: Escaped,
    /// Inside of the innermost group.
    masks: Masks,
}

impl Intake {
    fn run(&self, segment: SegmentId, commands: Rc<[CommandId]>) -> Run {
        Run {
            segment,
            commands,
            placement: self.placement,
            host_delta: self.host_delta,
            clip: self.clip,
            masks: Rc::clone(&self.masks),
        }
    }

    /// Makes `run` what [`Self::run`] would, but for its commands.
    fn place(&self, run: &mut Run) {
        run.placement = self.placement;
        run.host_delta = self.host_delta;
        run.clip = self.clip;
        if !Rc::ptr_eq(&run.masks, &self.masks) {
            run.masks = Rc::clone(&self.masks);
        }
    }

    /// Whether the clip the owner of `layer` paints under does not apply:
    /// one further in replaces it. That one belongs where it is, unlike a
    /// clip that is fixed to the viewport.
    fn is_outside_the_clip_of(&self, layer: &Layer) -> bool {
        layer.clip.is_some()
            // Nothing is outside of the whole viewport.
            && layer.clip != self.root_replace
            && self.nearest_replace.is_some()
            && self.nearest_replace != layer.nearest_replace
    }
}

impl Checked {
    /// Whether it is in the frame, and in no section.
    fn is_plain(&self) -> bool {
        self.usable().is_ok_and(|intake| intake.path.is_empty())
    }

    /// Every segment is checked before any is used, so that a broken one is
    /// left out as a whole.
    fn usable(&self) -> Result<&Intake, ExcludeReason> {
        let intake = self.intake.as_ref().map_err(|reason| *reason)?;
        self.lost.map_or(Ok(intake), Err)
    }
}

impl Segments {
    /// Lets go of what a frame reaches. While `is_kept` every segment is
    /// still in the scene, and what the last frame knew says what differs.
    pub(super) fn forget(&mut self, reach: &Reach, is_kept: bool) {
        match (reach, is_kept) {
            (Reach::Everything, true) => {
                for checked in self.checked.values_mut() {
                    checked.is_stale = true;
                }
            }
            (Reach::Everything, false) => self.checked.clear(),
            (Reach::Segments(segments), true) => {
                for &segment in segments {
                    if let Some(checked) = self.checked.get_mut(segment) {
                        checked.is_stale = true;
                    }
                }
            }
            (Reach::Segments(segments), false) => {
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

    /// Derives what is missing or stale, and looks again at the segments whose
    /// commands were `updated`, or at all when the order `is_new`.
    ///
    /// A segment in no section takes part in nothing but its own runs. While
    /// all that changed are such segments, before and after, `runs` are
    /// brought up to date and this returns which of them changed. Otherwise
    /// they have to be cut again.
    pub(super) fn check<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        resolver: &mut Resolver<'_, P>,
        view: &View,
        updated: &FxHashSet<SegmentId>,
        is_new: bool,
        runs: &mut [Run],
    ) -> Option<Vec<bool>> {
        self.passes += 1;
        let pass = self.passes;
        let mut paths = Paths::new(scene, resolver.properties(), view.host_offset);
        let known = self.checked.values().filter(|checked| !checked.is_stale);
        let missing = self.runs.len().saturating_sub(known.count());
        resolver.reserve(missing);
        paths.reserve(missing);
        let mut keeps_cut = !is_new;
        let mut runs = runs.iter_mut();
        let mut changed = Vec::with_capacity(self.runs.len());
        for (segment, commands) in &self.runs {
            let segment = *segment;
            let Some(entry) = self.checked.entry(segment) else {
                continue;
            };
            let mut derive = || {
                let groups = scene.groups(segment).unwrap_or_default();
                intake(resolver, &mut paths, view, &groups)
            };
            let checked = match entry {
                Entry::Vacant(entry) => {
                    keeps_cut = false;
                    entry.insert(Checked {
                        is_stale: false,
                        intake: derive(),
                        lost: None,
                        pass,
                        is_changed: true,
                    })
                }
                Entry::Occupied(entry) => entry.into_mut(),
            };
            if checked.pass != pass {
                checked.pass = pass;
                checked.is_changed = is_new || checked.is_stale || updated.contains(&segment);
                if checked.is_changed {
                    keeps_cut &= checked.is_plain();
                    checked.lost = None;
                }
                if std::mem::take(&mut checked.is_stale) {
                    checked.intake = derive();
                }
            }
            if checked.is_changed
                && checked.lost.is_none()
                && let Ok(intake) = &checked.intake
            {
                checked.lost = unplaceable(scene, intake.placement, commands);
            }
            if !keeps_cut {
                continue;
            }
            // One that is left out has no run.
            let Ok(intake) = checked.usable() else {
                keeps_cut = !checked.is_changed;
                continue;
            };
            let run = runs.next().filter(|run| run.segment == segment);
            let Some(run) = run.filter(|_| !checked.is_changed || intake.path.is_empty()) else {
                keeps_cut = false;
                continue;
            };
            if checked.is_changed {
                intake.place(run);
            }
            changed.push(checked.is_changed);
        }
        (keeps_cut && runs.next().is_none()).then_some(changed)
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

    pub(super) fn cut<C>(
        &self,
        scene: &Scene<C>,
        properties: &impl PropertySource,
        view: &View,
    ) -> Isolation {
        let mut paths = Paths::new(scene, properties, view.host_offset);
        let mut cut = Cut::default();
        let mut reported = FxHashSet::default();
        for (segment, commands) in &self.runs {
            let segment = *segment;
            match self.checked.get(segment).map(Checked::usable) {
                Some(Ok(intake)) => {
                    cut.add(&mut paths, intake, segment, Rc::clone(commands));
                }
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
    paths: &mut Paths<'_, P>,
    view: &View,
    groups: &GroupRefs,
) -> Result<Intake, ExcludeReason> {
    let path = paths.path(resolver, groups)?;
    // The whole chain, although a target may use only the end of it.
    resolver.folded_clip(groups.clip)?;
    let nearest_replace = resolver.nearest_replace(groups.clip)?;
    let escaped = paths.escaped(resolver, nearest_replace)?;
    let within = path.last().map(|layer| layer.group.owner());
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
        nearest_replace,
        masks: paths.masks(groups.snap, within, &escaped)?,
        escaped,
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
    ordinals: FxHashMap<(LayerGroup, Option<Escape>), u32>,
}

impl Cut {
    fn add(
        &mut self,
        paths: &mut Paths<'_, impl PropertySource>,
        intake: &Intake,
        segment: SegmentId,
        commands: Rc<[CommandId]>,
    ) {
        let mut escapes_outer = false;
        for (depth, layer) in intake.path.iter().enumerate() {
            let section = self.open.get(depth).copied();
            let open = section.map(|index| self.isolation.sections[index].key);
            let open = open.filter(|key| key.group == layer.group);
            let closed_before = {
                let opened = self.opened.get(&layer.group).copied().unwrap_or(0);
                opened > usize::from(open.is_some())
            };
            let owner = layer.group.owner();
            // Content under such a clip cannot composite with the rest when
            // the rest is clipped, or when it is painted elsewhere: outside
            // a mask the rest is inside of, for one. Nor can the clip be
            // inside of a transform, which would move it.
            let is_opacity = matches!(layer.effect, SectionEffect::Opacity(_));
            let fixed = intake.root_replace.filter(|replace| {
                (layer.clip.is_some() || closed_before || !is_opacity || escapes_outer)
                    && paths.is_inside(intake.snap, replace.owner, owner)
            });
            escapes_outer |= fixed.is_some();
            let is_outside = fixed.is_none() && intake.is_outside_the_clip_of(layer);
            // Another clip can apply inside of an opacity as well, which keeps
            // the group together.
            let escape = match (fixed, intake.nearest_replace) {
                (Some(clip), _) => Some(Escape::Viewport(clip)),
                (None, Some(clip)) if self.has_other_masks(paths, intake, layer, depth) => {
                    Some(Escape::Unmasked(clip))
                }
                _ => (is_outside && !is_opacity).then_some(Escape::Unclipped),
            };
            let escaped = match escape {
                Some(_) => &intake.escaped,
                None => &layer.escaped,
            };
            let masks = self.masks_around(paths, layer, depth, escaped);
            let is_open = open.is_some_and(|key| key.escape == escape)
                && section.is_some_and(|index| self.isolation.sections[index].masks == masks);
            if !is_open {
                self.open.truncate(depth);
                self.open(layer, escape, masks);
            }
            if is_outside && is_opacity {
                let outer = depth.checked_sub(1).map(|outer| self.open[outer]);
                self.isolation.sections[self.open[depth]].boundary = self.boundary(outer);
            }
        }
        self.open.truncate(intake.path.len());

        let index = self.isolation.runs.len();
        self.isolation.runs.push(intake.run(segment, commands));
        self.push(SectionItem::Run(index));
    }

    /// The masks around the section of `layer`, at `depth`, but for the
    /// `escaped` ones.
    fn masks_around(
        &self,
        paths: &mut Paths<'_, impl PropertySource>,
        layer: &Layer,
        depth: usize,
        escaped: &Escaped,
    ) -> Masks {
        let outer = depth.checked_sub(1).map(|outer| self.open[outer]);
        let within = outer.map(|outer| self.isolation.sections[outer].key.group.owner());
        // The layer has found its way up already.
        let snap = Some(SnapNodeId(layer.group.owner()));
        paths.masks(snap, within, escaped).unwrap_or_default()
    }

    /// Whether the masks around the section of `layer`, at `depth`, are not
    /// the same for the group and for the next run.
    fn has_other_masks(
        &self,
        paths: &mut Paths<'_, impl PropertySource>,
        intake: &Intake,
        layer: &Layer,
        depth: usize,
    ) -> bool {
        if intake.escaped == layer.escaped {
            return false;
        }
        let masks = [&intake.escaped, &layer.escaped]
            .map(|escaped| self.masks_around(paths, layer, depth, escaped));
        masks[0] != masks[1]
    }

    /// What everything in `section` composites under, or in the root target.
    fn boundary(&self, section: Option<usize>) -> Option<ClipNodeId> {
        section.and_then(|index| self.isolation.sections[index].boundary)
    }

    fn open(&mut self, layer: &Layer, escape: Option<Escape>, masks: Masks) {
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
            boundary: match escape {
                Some(Escape::Viewport(clip)) => Some(clip),
                Some(Escape::Unclipped | Escape::Unmasked(_)) => {
                    self.boundary(self.open.last().copied())
                }
                None => layer.clip,
            },
            effect: layer.effect,
            host_delta: layer.host_delta,
            masks,
            items: Vec::new(),
            decision: Decision::Isolate(IsolateReason::Policy),
            looks_behind: false,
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
