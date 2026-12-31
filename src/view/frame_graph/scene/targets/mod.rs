//! Stage 3: the targets that show, their geometry, and what is drawn into
//! each.
//!
//! The root target and every isolated section are targets. A target that
//! nothing would be seen of is dead: nothing composites it and it has no
//! list. What cannot be drawn is left out and reported; the rest does not
//! depend on it.

pub(crate) mod backdrops;
pub(crate) mod behind;
pub(crate) mod changes;
pub(crate) mod draw;
pub(crate) mod drawn_lists;
pub(crate) mod formats;
mod lists;
mod projection;
pub(crate) mod raster;
pub(crate) mod retain;
mod surfaces;

use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::bounds::Bounds;
use super::isolate::{ChangedRuns, Isolation, SectionKey};
use super::resolve::properties::PropertySource;
use super::resolve::{Resolver, SegmentPlacement};
use super::view::View;
use super::{CommandId, Scene};
use crate::ui::Rect;
use crate::view::node_arena::NodeKey;
use lists::{Drawn, KeptList, Receiver, ReceiverKind};
use raster::Raster;
use surfaces::{Item, Surface};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Targets {
    /// Drawn into the root target.
    pub root: EntryList,
    /// Every other target that shows, before the one that composites it.
    pub targets: Vec<Target>,
    pub dead: Vec<(SectionKey, DeadReason)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Target {
    pub key: SectionKey,
    pub raster: Raster,
    pub entries: EntryList,
    /// See [`Section::looks_behind`](super::isolate::Section::looks_behind).
    pub looks_behind: bool,
}

/// What is drawn into a target, in order, and how that came about.
#[derive(Clone, Debug, Default)]
pub(crate) struct EntryList {
    pub entries: Rc<Vec<Entry>>,
    pub change: Option<ListChange>,
}

/// A list that differs from an earlier one only in some places.
#[derive(Clone, Debug)]
pub(crate) struct ListChange {
    /// As long as the list itself.
    pub before: Rc<Vec<Entry>>,
    /// The places, in order. The entries there can be equal, and draw
    /// something else all the same.
    pub places: Vec<usize>,
}

impl std::ops::Deref for EntryList {
    type Target = [Entry];

    fn deref(&self) -> &[Entry] {
        &self.entries
    }
}

/// How it came about does not count.
impl PartialEq for EntryList {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeadReason {
    /// Nothing is drawn into it.
    Empty,
    /// Its content is too large to count its pixels, or not finite.
    NoSize,
    /// Its transform leaves no quad: it is seen edge-on, has collapsed, or
    /// reaches the eye.
    NoPlace,
    /// Its clip leaves nothing.
    Clipped,
    /// It lies outside of what its receiver holds.
    Outside,
    /// Its opacity leaves nothing.
    Transparent,
    /// Nothing passes the masks around it.
    Masked,
    /// The target it composites into is dead.
    Receiver,
}

/// A step of a target's list. Scissors are in physical pixels of the target.
///
/// Opaque commands are not numbered here: the command list the entries end
/// up in does that, because only there it is known what each one draws.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Entry {
    Draw(Draw),
    /// Draws the mask where the stencil equals [`DrawState::stencil`] and
    /// raises it by one. No color.
    PushMask(Mask),
    /// Draws the mask where the stencil equals [`DrawState::stencil`] and
    /// lowers it by one. No color.
    PopMask(Mask),
    Composite(Composite),
    Layer(Layer),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Draw {
    pub command: CommandId,
    pub state: DrawState,
}

/// The round rectangle an owner clips its contents to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mask {
    pub owner: NodeKey,
    /// Before the state places it.
    pub rect: Rect,
    /// Top left, top right, bottom right, bottom left.
    pub radii: [f32; 4],
    pub state: DrawState,
}

/// What the frame decides about a command, as opposed to its author.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrawState {
    /// Applied before `delta`, one step after the other.
    pub placement: SegmentPlacement,
    /// From the viewport into the target.
    pub delta: [f32; 2],
    pub opacity: f32,
    pub scissor: Option<[u32; 4]>,
    /// What the stencil has to equal.
    pub stencil: u8,
}

/// Draws another target. Everything but the scissor is in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Composite {
    pub target: SectionKey,
    pub destination: Bounds,
    /// For a transform, the corners of the destination: bottom left, bottom
    /// right, top right, top left.
    pub quad: Option<[[f32; 2]; 4]>,
    /// The part of the other target that is its content.
    pub source: Bounds,
    /// Where the other target's first pixel lands, in its own physical
    /// pixels. Means nothing for a transform.
    pub origin: [f32; 2],
    pub opacity: f32,
    pub scissor: Option<[u32; 4]>,
    pub stencil: u8,
}

/// Entries whose masks do not fit into the target's stencil any more. They go
/// into a scratch target of the same size and translation, cleared to
/// transparent with an empty stencil, which then covers this one texel for
/// texel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layer {
    pub entries: Vec<Entry>,
    pub scissor: Option<[u32; 4]>,
    pub stencil: u8,
}

/// The targets of a scene, kept from frame to frame.
#[derive(Default)]
pub(super) struct TargetPlanner {
    /// By target; the root target has no key.
    lists: FxHashMap<Option<SectionKey>, KeptList>,
    pub targets: Targets,
}

impl TargetPlanner {
    /// `resolver` and `view` are the ones the scene was isolated with, and
    /// `changed` what differs from the last isolation.
    pub(super) fn update<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        resolver: &mut Resolver<'_, P>,
        view: &View,
        isolation: &Isolation,
        changed: &ChangedRuns,
    ) {
        let runs = &isolation.runs;
        let root = Raster::root(view);
        let (root_items, mut surfaces) = surfaces::dissolve(isolation);
        surfaces::measure(scene, resolver, view, runs, &root, &mut surfaces);
        let items: Vec<_> = surfaces
            .iter_mut()
            .map(|surface| std::mem::take(&mut surface.items))
            .collect();

        let mut old = std::mem::take(&mut self.lists);
        let mut drawn = vec![Drawn::Nothing; surfaces.len()];
        let mut entries = vec![EntryList::default(); surfaces.len()];
        let mut list = |key, receiver: Receiver, items: Vec<Item>, drawn: &mut [Drawn]| {
            let lists = lists::Lists {
                scene,
                view,
                runs,
                changed,
                surfaces: &surfaces,
            };
            let kept = lists.list(resolver, receiver, items, old.remove(&key), drawn);
            let entries = kept.entries.clone();
            self.lists.insert(key, kept);
            entries
        };
        // What a target shows has its list first, so that nothing composites
        // an empty target.
        for ((index, surface), items) in surfaces.iter().enumerate().zip(items).rev() {
            let Ok(geometry) = &surface.geometry else {
                continue;
            };
            let receiver = Receiver {
                raster: geometry.raster,
                kind: ReceiverKind::Surface {
                    boundary: surface.boundary,
                },
            };
            entries[index] = list(Some(surface.key), receiver, items, &mut drawn);
            if !entries[index].is_empty() {
                drawn[index] = Drawn::Content;
            }
        }
        let receiver = Receiver {
            raster: root,
            kind: ReceiverKind::Root,
        };
        let root = list(None, receiver, root_items, &mut drawn);

        let fates = fates(&surfaces, &drawn);
        let mut targets = Targets {
            root,
            ..Targets::default()
        };
        for ((surface, fate), entries) in surfaces.iter().zip(fates).zip(entries).rev() {
            match fate {
                Ok(raster) => targets.targets.push(Target {
                    key: surface.key,
                    raster,
                    entries,
                    looks_behind: surface.looks_behind,
                }),
                Err(reason) => targets.dead.push((surface.key, reason)),
            }
        }
        self.targets = targets;
    }
}

/// A surface lives when its receiver does and composites it.
fn fates(surfaces: &[Surface], drawn: &[Drawn]) -> Vec<Result<Raster, DeadReason>> {
    let mut fates = Vec::<Result<Raster, DeadReason>>::with_capacity(surfaces.len());
    for (surface, drawn) in surfaces.iter().zip(drawn) {
        let receiver_is_dead = surface.receiver.is_some_and(|outer| fates[outer].is_err());
        fates.push(match (&surface.geometry, drawn) {
            (Err(reason), _) => Err(*reason),
            (Ok(_), Drawn::Nothing) => Err(DeadReason::Empty),
            (Ok(_), _) if receiver_is_dead => Err(DeadReason::Receiver),
            (Ok(_), Drawn::Content) => Err(DeadReason::Masked),
            (Ok(geometry), Drawn::Shown) => Ok(geometry.raster),
        });
    }
    fates
}
