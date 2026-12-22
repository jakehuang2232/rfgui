//! Cutting the paint order into sections.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SecondaryMap;

use super::path::{Layer, Paths};
use super::{
    Decision, Escape, Escaped, ExcludeReason, Excluded, IsolateReason, Isolation, LayerGroup, Run,
    Section, SectionEffect, SectionItem, SectionKey,
};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::dependents::Reach;
use crate::view::frame_graph::scene::groups::{GroupRefs, SnapNodeId};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, MaskEdge, OrderItem, Scene, SegmentId};
use crate::view::node_arena::NodeKey;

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
    nearest_replace: Option<ClipNodeId>,
    escaped: Escaped,
}

impl Intake {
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
                Some(Ok(intake)) => {
                    cut.add(scene, &mut paths, intake, segment, Rc::clone(commands));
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
    paths: &mut Paths<'_>,
    view: &View,
    groups: &GroupRefs,
) -> Result<Intake, ExcludeReason> {
    let path = paths.path(resolver, groups)?;
    // The whole chain, although a target may use only the end of it.
    resolver.folded_clip(groups.clip)?;
    let nearest_replace = resolver.nearest_replace(groups.clip)?;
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
        escaped: paths.escaped(resolver, nearest_replace)?,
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
    /// The section each run is in.
    run_sections: Vec<Option<usize>>,
    masks: OpenMasks,
    /// How many sections of each group there are so far.
    opened: FxHashMap<LayerGroup, usize>,
    ordinals: FxHashMap<(LayerGroup, Option<Escape>), u32>,
}

/// The masks that have begun and not ended yet, in paint order.
#[derive(Default)]
struct OpenMasks {
    open: Vec<OpenMask>,
    /// The first run that is not looked at yet.
    next_run: usize,
}

#[derive(PartialEq)]
struct OpenMask {
    owner: Option<NodeKey>,
    /// Both of its ends are in the same one.
    section: Option<usize>,
}

impl Cut {
    fn add<C>(
        &mut self,
        scene: &Scene<C>,
        paths: &mut Paths<'_>,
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
            let mut escape = match (fixed, intake.nearest_replace) {
                (Some(clip), _) => Some(Escape::Viewport(clip)),
                (None, Some(clip)) if self.leaves_a_mask(scene, intake, layer, depth) => {
                    Some(Escape::Unmasked(clip))
                }
                _ => (is_outside && !is_opacity).then_some(Escape::Unclipped),
            };
            // Both ends of a mask have to be in one target. What is inside of
            // it stays with them and is clipped as they are.
            if fixed.is_none()
                && let Some(key) = open
                && key.escape != escape
                && self.has_open_mask(scene, depth)
            {
                escape = key.escape;
            }
            if open.is_none_or(|key| key.escape != escape) {
                self.open.truncate(depth);
                let escaped = match escape {
                    Some(Escape::Unmasked(_)) => &intake.escaped,
                    _ => &layer.escaped,
                };
                self.open(layer, escape, Rc::clone(escaped));
            }
            if is_outside && is_opacity {
                let outer = depth.checked_sub(1).map(|outer| self.open[outer]);
                self.isolation.sections[self.open[depth]].boundary = self.boundary(outer);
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
            escaped: Rc::clone(&intake.escaped),
        });
        self.run_sections.push(self.open.last().copied());
        self.push(SectionItem::Run(index));
    }

    /// Whether the next run is inside of a mask that began in the open section
    /// at `depth`, or in one inside of it.
    fn has_open_mask<C>(&mut self, scene: &Scene<C>, depth: usize) -> bool {
        self.find_open_masks(scene);
        let inside = &self.open[depth..];
        let mut sections = self.masks.open.iter().filter_map(|mask| mask.section);
        sections.any(|section| inside.contains(&section))
    }

    /// Whether a mask around the section of `layer`, at `depth`, applies to
    /// the group and not to the next run.
    fn leaves_a_mask<C>(
        &mut self,
        scene: &Scene<C>,
        intake: &Intake,
        layer: &Layer,
        depth: usize,
    ) -> bool {
        if intake.escaped.is_empty() {
            return false;
        }
        self.find_open_masks(scene);
        let around = &self.open[..depth];
        self.masks.open.iter().any(|mask| {
            mask.section.is_none_or(|index| around.contains(&index))
                && mask.owner.is_some_and(|owner| {
                    intake.escaped.contains(&owner) && !layer.escaped.contains(&owner)
                })
        })
    }

    /// Goes on to the last run.
    fn find_open_masks<C>(&mut self, scene: &Scene<C>) {
        let (masks, runs) = (&mut self.masks, &self.isolation.runs);
        for index in std::mem::replace(&mut masks.next_run, runs.len())..runs.len() {
            let run = &runs[index];
            let edges = run.commands.iter();
            for edge in edges.filter_map(|&id| scene.command(id)?.traits.mask) {
                let snap = scene.groups(run.segment).and_then(|groups| groups.snap);
                let mask = OpenMask {
                    owner: snap.map(|snap| snap.0),
                    section: self.run_sections[index],
                };
                match edge {
                    MaskEdge::Push => masks.open.push(mask),
                    MaskEdge::Pop => {
                        if let Some(at) = masks.open.iter().rposition(|open| *open == mask) {
                            masks.open.remove(at);
                        }
                    }
                }
            }
        }
    }

    /// What everything in `section` composites under, or in the root target.
    fn boundary(&self, section: Option<usize>) -> Option<ClipNodeId> {
        section.and_then(|index| self.isolation.sections[index].boundary)
    }

    fn open(&mut self, layer: &Layer, escape: Option<Escape>, escaped: Escaped) {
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
            escaped,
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
