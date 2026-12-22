//! Which targets still hold what a frame would draw into them.
//!
//! A record says what a target was last drawn from. While that stays the
//! same the target keeps its version, and whatever shows it depends on the
//! version, not on the texture. So a target that is not kept, because it does
//! not fit into the budget, does not make its receiver draw again.
//!
//! What a texture holds counts from the moment the frame that drew it is
//! submitted. A frame that is not leaves nothing to rely on.

use rustc_hash::{FxHashMap, FxHashSet};

use super::raster::Raster;
use super::{Composite, Draw, DrawState, Entry, Targets};
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{MaskEdge, Scene};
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
    /// What a command reads this frame.
    pub input: &'a dyn Fn(&C) -> Option<I>,
    /// Asked once for each target, inner ones first, whether its texture fits
    /// into what may be kept.
    pub claim: &'a mut dyn FnMut(&Raster) -> bool,
    /// Whether the texture still exists as the raster needs it.
    pub is_resident: &'a dyn Fn(TargetTexture, &Raster) -> bool,
    /// Whether the root target still shows the last submitted frame.
    pub root_is_kept: bool,
}

struct Root<I> {
    size: [u32; 2],
    scale: f32,
    steps: Vec<Step<I>>,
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
    steps: Vec<Step<I>>,
    /// The texture holds this version.
    is_held: bool,
    /// The open frame draws this version into the texture.
    is_drawn: bool,
}

/// An [`Entry`] with everything that decides its pixels. Steps are the same
/// when the target moves by whole pixels with all it holds.
enum Step<I> {
    Draw {
        state: DrawState,
        mask: Option<MaskEdge>,
        content: Option<ContentVersion>,
        input: Option<I>,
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
        let mut released = self.end(false);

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
            let steps = self.steps(scene, &target.entries, supply.input);
            self.update(target.key, &target.raster, steps);
        }
        let steps = self.steps(scene, &targets.root, supply.input);
        if self.update_root(view, steps) && supply.root_is_kept {
            return (None, released);
        }
        self.is_open = true;

        let mut planned = Vec::with_capacity(targets.targets.len());
        for target in &targets.targets {
            planned.push((target, (supply.claim)(&target.raster)));
        }
        let mut shown = FxHashSet::default();
        add_shown(&targets.root, &mut shown);
        let mut uses = Vec::with_capacity(planned.len());
        for (target, keep) in planned.into_iter().rev() {
            let Some(record) = self.records.get_mut(&target.key) else {
                uses.push(TargetUse::Skip);
                continue;
            };
            if !keep && std::mem::take(&mut record.is_held) {
                released.push(record.texture);
            }
            uses.push(if !shown.contains(&target.key) {
                TargetUse::Skip
            } else if record.is_held && (supply.is_resident)(record.texture, &target.raster) {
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

    /// Closes the open frame, if there is one, and returns the textures
    /// nothing needs any more.
    pub(crate) fn end(&mut self, submitted: bool) -> Vec<TargetTexture> {
        if !std::mem::take(&mut self.is_open) {
            return Vec::new();
        }
        if !submitted {
            self.root = None;
            let records = self.records.drain();
            return records.map(|(_, record)| record.texture).collect();
        }
        for record in self.records.values_mut() {
            record.is_held |= std::mem::take(&mut record.is_drawn);
        }
        if let Some(root) = &mut self.root {
            root.is_held = std::mem::take(&mut root.is_drawn);
        }
        Vec::new()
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

    /// The textures that hold something a later frame can show.
    pub(crate) fn held(&self) -> impl Iterator<Item = TargetTexture> {
        let held = self.records.values().filter(|record| record.is_held);
        held.map(|record| record.texture)
    }

    /// Whether the last submitted frame drew the same.
    fn update_root(&mut self, view: &View, steps: Vec<Step<I>>) -> bool {
        let (size, scale) = (view.target_size, view.scale);
        if let Some(root) = &mut self.root
            && (root.size, root.scale) == (size, scale)
            && are_same(&root.steps, &steps, f64::from(scale))
        {
            root.is_drawn = true;
            return root.is_held;
        }
        self.root = Some(Root {
            size,
            scale,
            steps,
            is_held: false,
            is_drawn: true,
        });
        false
    }

    fn update(&mut self, key: SectionKey, raster: &Raster, steps: Vec<Step<I>>) {
        let &Raster { size, scale, .. } = raster;
        let mut texture = None;
        if let Some(record) = self.records.get(&key) {
            // The old steps stay, so that small moves do not add up.
            if (record.size, record.scale) == (size, scale)
                && are_same(&record.steps, &steps, f64::from(scale))
            {
                return;
            }
            texture = Some(record.texture);
        }
        self.last_version += 1;
        let texture = texture.unwrap_or_else(|| {
            self.last_texture += 1;
            TargetTexture(self.last_texture)
        });
        let record = Record {
            texture,
            version: self.last_version,
            size,
            scale,
            steps,
            is_held: false,
            is_drawn: false,
        };
        self.records.insert(key, record);
    }

    fn steps<C>(
        &self,
        scene: &Scene<C>,
        entries: &[Entry],
        input: &dyn Fn(&C) -> Option<I>,
    ) -> Vec<Step<I>> {
        let draw = |draw: &Draw, mask| {
            let command = scene.command(draw.command);
            Step::Draw {
                state: draw.state,
                mask,
                content: command.map(|command| command.content),
                input: command.and_then(|command| input(&command.params)),
            }
        };
        let step = |entry: &Entry| match entry {
            Entry::Draw(it) => draw(it, None),
            Entry::PushMask(it) => draw(it, Some(MaskEdge::Push)),
            Entry::PopMask(it) => draw(it, Some(MaskEdge::Pop)),
            Entry::Composite(composite) => {
                let shown = self.records.get(&composite.target);
                Step::Composite {
                    composite: *composite,
                    version: shown.map(|shown| shown.version),
                }
            }
            Entry::Layer(layer) => Step::Layer {
                steps: self.steps(scene, &layer.entries, input),
                scissor: layer.scissor,
                stencil: layer.stencil,
            },
        };
        entries.iter().map(step).collect()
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
    fn is_same(&self, new: &Self, scale: f64) -> bool {
        match (self, new) {
            (
                Self::Draw {
                    state,
                    mask,
                    content,
                    input,
                },
                Self::Draw {
                    state: new_state,
                    mask: new_mask,
                    content: new_content,
                    input: new_input,
                },
            ) => {
                (content, mask, input) == (new_content, new_mask, new_input)
                    && is_same_state(state, new_state, scale)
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
