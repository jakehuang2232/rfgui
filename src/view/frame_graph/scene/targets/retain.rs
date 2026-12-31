//! Which targets still hold what a frame would draw into them.
//!
//! A record says what a target was last drawn from. While that stays the
//! same the target keeps its version, and whatever shows it depends on the
//! version, not on the texture. So a target that is not kept, because it does
//! not fit into the budget, does not make its receiver draw again.
//!
//! What a texture holds counts from the moment the frame that drew it is
//! submitted. A frame that is not only costs what it was to draw: the other
//! textures still hold what they did.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::changes::{Area, Changes, Extent};
use super::raster::Raster;
use super::{Composite, DrawState, Entry, EntryList, Mask, Target, Targets};
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::schedule::command::ContentVersion;

#[cfg(test)]
mod tests;

/// How far something can be from where it was drawn, in physical pixels,
/// without being drawn again. Adding the same offsets up from another start
/// rounds differently, by less than this; and coverage has 8 bits, so by
/// this much it changes one step at most.
const SAME_PLACE: f64 = 1.0 / 256.0;

/// Names the texture of a target for as long as its record lives. Never used
/// again after that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TargetTexture(pub u64);

/// What a frame does with a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetUse {
    /// Nothing the frame draws shows it.
    Skip,
    /// Draws its list. Without a texture to keep, into one for this frame.
    Draw(Option<TargetTexture>),
    /// Shows what the texture already holds.
    Reuse(TargetTexture),
}

/// `I` is what a command reads besides its own content.
pub(crate) struct RetainedTargets<I> {
    records: FxHashMap<SectionKey, Record<I>>,
    /// What the root target was last drawn from.
    root: Option<Root<I>>,
    last_texture: u64,
    last_version: u64,
    /// A frame was planned and did not end yet.
    is_open: bool,
}

/// What the frame around a target provides.
pub(crate) struct Supply<'a, C, I> {
    /// What a command reads this frame. `None` is for a command that never
    /// reads anything, as long as it is the same.
    pub input: &'a dyn Fn(&C) -> Option<I>,
    /// Asked only if the scene has a backdrop.
    pub extent: Extent<'a, C>,
    /// Asked once for each target, inner ones first, whether its texture fits
    /// into what may be kept. Targets come with their index.
    pub claim: &'a mut dyn FnMut((usize, &Target)) -> bool,
    /// Whether the texture still exists as the target needs it.
    pub is_resident: &'a dyn Fn(TargetTexture, (usize, &Target)) -> bool,
    /// Whether the root target still shows the last submitted frame.
    pub root_is_kept: bool,
}

struct Root<I> {
    size: [u32; 2],
    scale: f32,
    drawn: Drawn<I>,
    /// The last submitted frame drew these steps.
    is_held: bool,
    is_drawn: bool,
}

struct Record<I> {
    texture: TargetTexture,
    /// Changes with the content, never back.
    version: u64,
    size: [u32; 2],
    scale: f32,
    drawn: Drawn<I>,
    /// What shows it shows what is behind its element as well.
    looks_behind: bool,
    /// The texture holds this version.
    is_held: bool,
    /// The open frame draws this version into the texture.
    is_drawn: bool,
    /// Something the last frame drew shows it.
    is_shown: bool,
}

/// What a target was last drawn from, and what the last frame would have
/// drawn, which can differ by less than can be seen.
struct Drawn<I> {
    /// One for each of `entries`.
    steps: Vec<Step<I>>,
    /// The last frame's.
    entries: Rc<Vec<Entry>>,
    /// The steps that depend on more than their entry and its command.
    open: Vec<usize>,
    /// Not all steps are the last frame's.
    has_drifted: bool,
    /// Where each step draws, if one of them shows what is behind it.
    areas: Option<Vec<Area>>,
    /// Kept only along with `areas`.
    changes: Changes,
}

/// An [`Entry`] with everything that decides its pixels. Steps are the same
/// when the target moves by whole pixels with all it holds.
#[derive(PartialEq)]
enum Step<I> {
    Draw {
        state: DrawState,
        content: Option<ContentVersion>,
        input: Option<I>,
    },
    Mask {
        edge: MaskEdge,
        mask: Mask,
    },
    Composite {
        composite: Composite,
        /// Of the target it shows.
        version: Option<u64>,
    },
    Layer {
        steps: Vec<Self>,
        scissor: Option<[u32; 4]>,
        stencil: u8,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum MaskEdge {
    Push,
    Pop,
}

impl<I> Default for RetainedTargets<I> {
    fn default() -> Self {
        Self {
            records: FxHashMap::default(),
            root: None,
            last_texture: 0,
            last_version: 0,
            is_open: false,
        }
    }
}

impl<I: PartialEq> RetainedTargets<I> {
    /// What to do with each of `targets.targets`, and the textures nothing
    /// needs any more. The frame then has to [`end`](Self::end). Without
    /// uses there is no frame to draw: the root target shows it already.
    pub(crate) fn plan<C>(
        &mut self,
        scene: &Scene<C>,
        targets: &Targets,
        view: &View,
        supply: Supply<'_, C, I>,
    ) -> (Option<Vec<TargetUse>>, Vec<TargetTexture>) {
        // Whether the last frame was submitted will never be known.
        self.end(false);
        let mut released = Vec::new();

        let alive: FxHashSet<_> = targets.targets.iter().map(|target| target.key).collect();
        self.records.retain(|key, record| {
            let is_alive = alive.contains(key);
            if !is_alive {
                released.push(record.texture);
            }
            is_alive
        });

        // What a target shows comes before it, so it has its version by then.
        for target in &targets.targets {
            self.update(scene, target, &supply);
        }
        if self.update_root(scene, view, &targets.root, &supply) && supply.root_is_kept {
            return (None, released);
        }
        self.is_open = true;

        let mut planned = Vec::with_capacity(targets.targets.len());
        for target in targets.targets.iter().enumerate() {
            planned.push((target, (supply.claim)(target)));
        }
        let mut shown = FxHashSet::default();
        add_shown(&targets.root, &mut shown);
        let mut uses = Vec::with_capacity(planned.len());
        for ((index, target), keep) in planned.into_iter().rev() {
            let Some(record) = self.records.get_mut(&target.key) else {
                uses.push(TargetUse::Skip);
                continue;
            };
            record.is_shown = shown.contains(&target.key);
            if !keep && std::mem::take(&mut record.is_held) {
                released.push(record.texture);
            }
            uses.push(if !record.is_shown {
                TargetUse::Skip
            } else if record.is_held && (supply.is_resident)(record.texture, (index, target)) {
                TargetUse::Reuse(record.texture)
            } else {
                record.is_held = false;
                record.is_drawn = keep;
                add_shown(&target.entries, &mut shown);
                TargetUse::Draw(keep.then_some(record.texture))
            });
        }
        uses.reverse();
        (Some(uses), released)
    }

    /// Closes the open frame, if there is one.
    pub(crate) fn end(&mut self, submitted: bool) {
        if !std::mem::take(&mut self.is_open) {
            return;
        }
        for record in self.records.values_mut() {
            record.is_held |= std::mem::take(&mut record.is_drawn) && submitted;
        }
        if let Some(root) = &mut self.root {
            root.is_held = std::mem::take(&mut root.is_drawn) && submitted;
        }
    }

    /// Gives up the textures the open frame does not show, which it only
    /// keeps in case a later one does.
    pub(crate) fn release_unshown(&mut self) -> Vec<TargetTexture> {
        let records = self.records.values_mut();
        let unshown = records.filter(|record| !record.is_shown);
        unshown
            .filter_map(|record| std::mem::take(&mut record.is_held).then_some(record.texture))
            .collect()
    }

    /// These textures do not hold what the open frame was to draw into them.
    /// Unless it `is_complete`, the root target does not either.
    pub(crate) fn distrust(&mut self, textures: &FxHashSet<TargetTexture>, is_complete: bool) {
        for record in self.records.values_mut() {
            record.is_drawn &= !textures.contains(&record.texture);
        }
        if let Some(root) = &mut self.root {
            root.is_drawn &= is_complete;
        }
    }

    /// The same commands draw something else from now on.
    pub(crate) fn forget(&mut self) {
        for record in self.records.values_mut() {
            record.is_held = false;
        }
        if let Some(root) = &mut self.root {
            root.is_held = false;
        }
    }

    /// The textures that hold something a later frame can show.
    pub(crate) fn held(&self) -> impl Iterator<Item = TargetTexture> {
        let held = self.records.values().filter(|record| record.is_held);
        held.map(|record| record.texture)
    }

    /// How the lists that show what is behind them changed with the last
    /// plan. The root target has no key.
    pub(crate) fn take_changes(&mut self) -> FxHashMap<Option<SectionKey>, Changes> {
        let records = self.records.iter_mut();
        let targets = records.map(|(key, record)| (Some(*key), &mut record.drawn));
        let root = self.root.iter_mut().map(|root| (None, &mut root.drawn));
        let asked = targets
            .chain(root)
            .filter(|(_, drawn)| drawn.areas.is_some());
        asked
            .map(|(key, drawn)| (key, std::mem::take(&mut drawn.changes)))
            .collect()
    }

    /// Whether the last submitted frame drew the same.
    fn update_root<C>(
        &mut self,
        scene: &Scene<C>,
        view: &View,
        entries: &EntryList,
        supply: &Supply<'_, C, I>,
    ) -> bool {
        let (size, scale) = (view.target_size, view.scale);
        let reader = Reader {
            scene,
            input: supply.input,
            extent: supply.extent,
            records: &self.records,
            scale,
        };
        let root = self.root.take();
        let root = root.filter(|root| (root.size, root.scale) == (size, scale));
        let (is_held, drawn) = match root {
            Some(mut root) => {
                let is_same = reader.update(&mut root.drawn, entries);
                (root.is_held && is_same, root.drawn)
            }
            None => (false, reader.read(entries)),
        };
        self.root = Some(Root {
            size,
            scale,
            drawn,
            is_held,
            is_drawn: true,
        });
        is_held
    }

    fn update<C>(&mut self, scene: &Scene<C>, target: &Target, supply: &Supply<'_, C, I>) {
        let Raster { size, scale, .. } = target.raster;
        // Nothing shows itself, so the others are enough to read from.
        let old = self.records.remove(&target.key);
        let reader = Reader {
            scene,
            input: supply.input,
            extent: supply.extent,
            records: &self.records,
            scale,
        };
        let record = match old {
            Some(mut record) if (record.size, record.scale) == (size, scale) => {
                record.looks_behind = target.looks_behind;
                if !reader.update(&mut record.drawn, &target.entries) {
                    self.last_version += 1;
                    record.version = self.last_version;
                    record.is_held = false;
                }
                record
            }
            old => {
                let drawn = reader.read(&target.entries);
                self.last_version += 1;
                let texture = old.map(|record| record.texture).unwrap_or_else(|| {
                    self.last_texture += 1;
                    TargetTexture(self.last_texture)
                });
                Record {
                    texture,
                    version: self.last_version,
                    size,
                    scale,
                    drawn,
                    looks_behind: target.looks_behind,
                    is_held: false,
                    is_drawn: false,
                    is_shown: false,
                }
            }
        };
        self.records.insert(target.key, record);
    }
}

/// Makes steps from entries.
struct Reader<'a, C, I> {
    scene: &'a Scene<C>,
    input: &'a dyn Fn(&C) -> Option<I>,
    extent: Extent<'a, C>,
    /// Of every target the entries show.
    records: &'a FxHashMap<SectionKey, Record<I>>,
    /// Physical pixels per logical pixel of the target.
    scale: f32,
}

impl<C, I: PartialEq> Reader<'_, C, I> {
    fn read(&self, list: &EntryList) -> Drawn<I> {
        let steps = self.steps(list);
        let open = steps.iter().enumerate();
        let open = open.filter_map(|(index, step)| step.is_open().then_some(index));
        let areas = self.areas(list);
        let changes = areas.as_ref().map(|_| Changes::everything());
        Drawn {
            open: open.collect(),
            steps,
            entries: Rc::clone(&list.entries),
            has_drifted: false,
            changes: changes.unwrap_or_default(),
            areas,
        }
    }

    /// Without a backdrop nobody asks for them.
    fn areas(&self, entries: &[Entry]) -> Option<Vec<Area>> {
        let shows_behind = |entry| self.shows_behind(entry);
        let is_asked = self.scene.has_backdrops() && entries.iter().any(shows_behind);
        is_asked.then(|| entries.iter().map(|entry| self.area(entry)).collect())
    }

    fn area(&self, entry: &Entry) -> Area {
        Area::of(entry, self.scene, self.extent, self.scale)
    }

    fn shows_behind(&self, entry: &Entry) -> bool {
        match entry {
            Entry::Draw(draw) => {
                let command = self.scene.command(draw.command);
                command.is_some_and(|command| command.traits.backdrop_of.is_some())
            }
            Entry::Composite(composite) => {
                let shown = self.records.get(&composite.target);
                shown.is_some_and(|shown| shown.looks_behind)
            }
            // A layer has its own picture.
            Entry::Layer(_) | Entry::PushMask(_) | Entry::PopMask(_) => false,
        }
    }

    /// Whether the list draws the same. If it does the old steps stay, so
    /// that small moves do not add up.
    fn update(&self, drawn: &mut Drawn<I>, list: &EntryList) -> bool {
        let scale = f64::from(self.scale);
        drawn.changes = Changes::default();
        let places: &[usize] = match &list.change {
            _ if Rc::ptr_eq(&list.entries, &drawn.entries) => &[],
            Some(change) if Rc::ptr_eq(&change.before, &drawn.entries) => &change.places,
            _ => {
                let new = self.read(list);
                if !are_same(&drawn.steps, &new.steps, scale) {
                    drawn.replace(new);
                    return false;
                }
                drawn.entries = new.entries;
                drawn.open = new.open;
                drawn.has_drifted = true;
                return true;
            }
        };
        drawn.entries = Rc::clone(&list.entries);
        let mut are_same = true;
        let mut has_new_kinds = false;
        let mut has_drifted = drawn.has_drifted;
        let has_backdrops = self.scene.has_backdrops();
        let mut read = |index: usize| {
            let (Some(entry), Some(old)) = (list.get(index), drawn.steps.get_mut(index)) else {
                return;
            };
            let new = self.step(entry);
            has_new_kinds |= new.is_open() != old.is_open();
            if old.is_same(&new, scale) {
                has_drifted |= *old != new;
                return;
            }
            *old = new;
            are_same = false;
            match &mut drawn.areas {
                Some(areas) => {
                    let area = self.area(entry);
                    let old = std::mem::replace(&mut areas[index], area);
                    drawn.changes.replace(index, old, area);
                }
                None => has_new_kinds |= has_backdrops && self.shows_behind(entry),
            }
        };
        places.iter().copied().for_each(&mut read);
        for &index in &drawn.open {
            // Read above already.
            if places.binary_search(&index).is_err() {
                read(index);
            }
        }
        drawn.has_drifted = has_drifted;
        // What is drawn again is drawn where everything is now.
        if !are_same && (has_drifted || has_new_kinds) {
            let known = std::mem::take(&mut drawn.changes);
            drawn.replace(self.read(list));
            drawn.changes.all.extend(known.all);
        }
        are_same
    }

    fn steps(&self, entries: &[Entry]) -> Vec<Step<I>> {
        entries.iter().map(|entry| self.step(entry)).collect()
    }

    fn step(&self, entry: &Entry) -> Step<I> {
        let mask = |edge, mask: &Mask| Step::Mask { edge, mask: *mask };
        match entry {
            Entry::Draw(draw) => {
                let command = self.scene.command(draw.command);
                Step::Draw {
                    state: draw.state,
                    content: command.map(|command| command.content),
                    input: command.and_then(|command| (self.input)(&command.params)),
                }
            }
            Entry::PushMask(it) => mask(MaskEdge::Push, it),
            Entry::PopMask(it) => mask(MaskEdge::Pop, it),
            Entry::Composite(composite) => {
                let shown = self.records.get(&composite.target);
                Step::Composite {
                    composite: *composite,
                    version: shown.map(|shown| shown.version),
                }
            }
            Entry::Layer(layer) => Step::Layer {
                steps: self.steps(&layer.entries),
                scissor: layer.scissor,
                stencil: layer.stencil,
            },
        }
    }
}

impl<I: PartialEq> Drawn<I> {
    /// Goes on from `new`, which draws something else. Also what differs by
    /// less than can be seen counts as a change, or many of those would add
    /// up without anybody noticing.
    fn replace(&mut self, mut new: Self) {
        if let Some((old, areas)) = self.areas.as_ref().zip(new.areas.as_ref()) {
            let is_same = |at: usize, new_at: usize| self.steps[at] == new.steps[new_at];
            new.changes = Changes::between(old, areas, is_same);
        }
        *self = new;
    }
}

/// Adds every target the entries composite.
fn add_shown(entries: &[Entry], shown: &mut FxHashSet<SectionKey>) {
    for entry in entries {
        match entry {
            Entry::Composite(composite) => {
                shown.insert(composite.target);
            }
            Entry::Layer(layer) => add_shown(&layer.entries, shown),
            Entry::Draw(_) | Entry::PushMask(_) | Entry::PopMask(_) => {}
        }
    }
}

/// `scale` turns logical pixels of the target into physical ones.
fn are_same<I: PartialEq>(old: &[Step<I>], new: &[Step<I>], scale: f64) -> bool {
    old.len() == new.len() && std::iter::zip(old, new).all(|(old, new)| old.is_same(new, scale))
}

impl<I: PartialEq> Step<I> {
    /// Whether it can change while its entry and the command do not.
    fn is_open(&self) -> bool {
        match self {
            Self::Draw { input, .. } => input.is_some(),
            Self::Mask { .. } => false,
            Self::Composite { .. } | Self::Layer { .. } => true,
        }
    }

    fn is_same(&self, new: &Self, scale: f64) -> bool {
        match (self, new) {
            (
                Self::Draw {
                    state,
                    content,
                    input,
                },
                Self::Draw {
                    state: new_state,
                    content: new_content,
                    input: new_input,
                },
            ) => {
                (content, input) == (new_content, new_input)
                    && is_same_state(state, new_state, scale)
            }
            // Whose it is does not matter.
            (
                Self::Mask { edge, mask },
                Self::Mask {
                    edge: new_edge,
                    mask: new,
                },
            ) => {
                (edge, mask.rect, mask.radii) == (new_edge, new.rect, new.radii)
                    && is_same_state(&mask.state, &new.state, scale)
            }
            (
                Self::Composite { composite, version },
                Self::Composite {
                    composite: new_composite,
                    version: new_version,
                },
            ) => version == new_version && is_same_composite(composite, new_composite, scale),
            (
                Self::Layer {
                    steps,
                    scissor,
                    stencil,
                },
                Self::Layer {
                    steps: new_steps,
                    scissor: new_scissor,
                    stencil: new_stencil,
                },
            ) => {
                (scissor, stencil) == (new_scissor, new_stencil)
                    && are_same(steps, new_steps, scale)
            }
            _ => false,
        }
    }
}

fn is_same_state(old: &DrawState, new: &DrawState, scale: f64) -> bool {
    let decided = |state: &DrawState| (state.opacity, state.scissor, state.stencil);
    decided(old) == decided(new) && are_near(translation(old), translation(new), scale)
}

/// Where a command's origin lands in the target. The steps cancel out when
/// the target moves with it, which only their sum shows.
fn translation(state: &DrawState) -> [f64; 2] {
    let placement = state.placement;
    let steps = [placement.origin, placement.snap, Some(state.delta)];
    steps
        .into_iter()
        .flatten()
        .fold([0.0; 2], |[x, y], [dx, dy]| {
            [x + f64::from(dx), y + f64::from(dy)]
        })
}

/// Which target it is does not matter, only what that holds.
fn is_same_composite(old: &Composite, new: &Composite, scale: f64) -> bool {
    let decided = |composite: &Composite| (composite.opacity, composite.scissor, composite.stencil);
    let are_near_at = |old: &[f32], new: &[f32], scale| {
        std::iter::zip(old, new)
            .all(|(old, new)| are_near([f64::from(*old)], [f64::from(*new)], scale))
    };
    let is_same_quad = match (&old.quad, &new.quad) {
        (None, None) => are_near_at(&old.origin, &new.origin, 1.0),
        (Some(old), Some(new)) => are_near_at(old.as_flattened(), new.as_flattened(), scale),
        _ => false,
    };
    decided(old) == decided(new)
        && is_same_quad
        && are_near_at(&old.destination, &new.destination, scale)
        && are_near_at(&old.source, &new.source, scale)
}

fn are_near<const N: usize>(old: [f64; N], new: [f64; N], scale: f64) -> bool {
    std::iter::zip(old, new).all(|(old, new)| (old - new).abs() * scale < SAME_PLACE)
}
