//! What is drawn into one target, in order.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::raster::Raster;
use super::surfaces::{Direct, Item, ItemKind, Surface, clip_below};
use super::{Composite, Draw, DrawState, Entry, EntryList, Layer, ListChange, Mask};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::bounds::{Bounds, moved};
use crate::view::frame_graph::scene::child_clips::ChildClip;
use crate::view::frame_graph::scene::isolate::{ChangedRuns, Run};
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::resolve::{Resolver, SegmentPlacement};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, CommandTraits, Scene};
use crate::view::frame_graph::schedule::command::Permits;
use crate::view::node_arena::NodeKey;

/// What a list is made for.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Receiver {
    pub raster: Raster,
    pub kind: ReceiverKind,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ReceiverKind {
    Root,
    /// Clipped at the boundary when it composites, not inside.
    Surface {
        boundary: Option<ClipNodeId>,
    },
}

/// A list with what it was made from, for the one the next frame makes.
pub(super) struct KeptList {
    receiver: Receiver,
    items: Vec<Item>,
    /// What each item came to.
    marks: Vec<Mark>,
    /// Of every mask around any item.
    shapes: Shapes,
    pub entries: EntryList,
}

/// The entries of one item, and what they depend on besides the item.
#[derive(Clone, Copy)]
struct Mark {
    masked: ClipArea,
    stencil: u8,
    start: usize,
    end: usize,
    kind: MarkKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkKind {
    /// Its entries are its own.
    Plain,
    /// It is not inside of the same masks as what comes before it. So it can
    /// take away the entry before it. Or its entries went into a [`Layer`].
    Masks,
}

/// What all lists of a frame are made from.
pub(super) struct Lists<'a, C> {
    pub scene: &'a Scene<C>,
    pub view: &'a View,
    pub runs: &'a [Run],
    pub changed: &'a ChangedRuns,
    pub surfaces: &'a [Surface],
}

impl<C> Lists<'_, C> {
    /// `drawn` holds, for every surface, whether it has anything to show, and
    /// takes note of the ones the list shows.
    pub(super) fn list<P: PropertySource>(
        &self,
        resolver: &mut Resolver<'_, P>,
        receiver: Receiver,
        items: Vec<Item>,
        old: Option<KeptList>,
        drawn: &mut [Drawn],
    ) -> KeptList {
        let is_unchanged = |old: &KeptList, index: usize| {
            let Some(old) = old.items.get(index) else {
                return false;
            };
            let ItemKind::Run { run, .. } = old.kind else {
                return false;
            };
            *old == items[index] && !self.changed.has(run)
        };
        let old = old.filter(|old| old.receiver == receiver);
        let old = match old {
            Some(old)
                if old.items.len() == items.len()
                    && (0..items.len()).all(|index| is_unchanged(&old, index))
                    && old
                        .shapes
                        .iter()
                        .all(|(&owner, shape)| *shape == self.shape(resolver, receiver, owner)) =>
            {
                return KeptList {
                    entries: EntryList {
                        change: None,
                        ..old.entries
                    },
                    ..old
                };
            }
            old => old,
        };

        let mut shapes = Shapes::default();
        let mut pen = Pen::new(receiver.raster);
        let capacity = old.as_ref().map_or(items.len(), |old| old.entries.len());
        pen.entries.reserve(capacity);
        let mut marks = Vec::with_capacity(items.len());
        // Of the entries that may not be the old list's.
        let mut places = Vec::new();
        let mut are_aligned = old.is_some();
        for (index, item) in items.iter().enumerate() {
            let start = pen.entries.len();
            pen.touched = start;
            let is_drawn = match item.kind {
                ItemKind::Run { .. } => true,
                ItemKind::Surface(index) => drawn[index] == Drawn::Content,
            };
            let has_new_masks = is_drawn
                && pen.enter(&item.masks, |owner| {
                    *shapes
                        .entry(owner)
                        .or_insert_with(|| self.shape(resolver, receiver, owner))
                });
            let mut mark = Mark {
                masked: pen.masked,
                stencil: pen.stencil,
                start,
                end: 0,
                kind: MarkKind::Plain,
            };
            let kept = old.as_ref().and_then(|old| {
                let kept = old.marks.get(index)?;
                Some((*kept, &old.entries, is_unchanged(old, index)))
            });
            are_aligned &= kept.is_some_and(|(kept, ..)| kept.start == mark.start);
            if let Some((kept, entries, true)) = kept
                && kept.kind == MarkKind::Plain
                && (kept.masked, kept.stencil) == (pen.masked, pen.stencil)
                && !has_new_masks
                && !pen.has_layer
            {
                // Without entries of its own it can be past the end, once a
                // mask around it was taken away.
                let entries = entries.get(kept.start..kept.end);
                pen.entries.extend_from_slice(entries.unwrap_or_default());
                are_aligned &= pen.entries.len() == kept.end;
                mark.end = pen.entries.len();
                marks.push(mark);
                continue;
            }
            match item.kind {
                ItemKind::Run { run, direct } => {
                    let run = &self.runs[run];
                    let place = place(resolver, self.view, receiver, run, direct);
                    for &command in run.commands.iter() {
                        if let Some(found) = self.scene.command(command) {
                            pen.draw(run, command, &found.traits, &place);
                        }
                    }
                }
                ItemKind::Surface(index) => {
                    if is_drawn && pen.composite(&self.surfaces[index]) {
                        drawn[index] = Drawn::Shown;
                    }
                }
            }
            if has_new_masks || pen.has_layer {
                mark.kind = MarkKind::Masks;
            }
            mark.end = pen.entries.len();
            are_aligned &= kept.is_some_and(|(kept, ..)| kept.end == mark.end);
            if are_aligned {
                pen.note_places(&mut places);
            }
            marks.push(mark);
        }
        // What is still open closes after the last item.
        pen.touched = pen.entries.len();
        pen.enter(&[], |_| None);
        pen.note_places(&mut places);
        let change = old
            .filter(|_| are_aligned && !pen.has_layer)
            .and_then(|old| {
                (old.entries.len() == pen.entries.len()).then_some(ListChange {
                    before: old.entries.entries,
                    places,
                })
            });
        KeptList {
            receiver,
            items,
            marks,
            shapes,
            entries: EntryList {
                entries: Rc::new(pen.entries),
                change,
            },
        }
    }

    /// `None` if the owner clips to nothing that can be told. Then its
    /// contents show.
    fn shape<P: PropertySource>(
        &self,
        resolver: &mut Resolver<'_, P>,
        receiver: Receiver,
        owner: NodeKey,
    ) -> Option<Shape> {
        let clip = *self.scene.child_clips().get(owner)?;
        let placement = resolver.placement(&clip.groups).ok()?;
        let delta = match receiver.kind {
            ReceiverKind::Root => {
                let delta = resolver.host_delta(clip.groups.snap, self.view.host_offset);
                delta.ok()?
            }
            ReceiverKind::Surface { .. } => receiver.raster.translation,
        };
        let rect = [clip.rect.x, clip.rect.y, clip.rect.width, clip.rect.height];
        let placed = placement
            .apply(rect)
            .and_then(|placed| moved(placed, delta));
        Some(Shape {
            clip,
            placement,
            delta,
            pixels: placed.map_or(ClipArea::Empty, |placed| receiver.raster.centers(placed)),
        })
    }
}

type Shapes = FxHashMap<NodeKey, Option<Shape>>;

/// What an owner clips its contents to, in one target.
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    clip: ChildClip,
    placement: SegmentPlacement,
    delta: [f32; 2],
    /// All a rectangle without round corners leaves.
    pixels: ClipArea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    Nothing,
    /// It has a list that is not empty.
    Content,
    /// And something composites it.
    Shown,
}

/// What the commands of a run have in common.
struct Place {
    delta: [f32; 2],
    opacity: f32,
    clip: ClipArea,
}

fn place<P: PropertySource>(
    resolver: &mut Resolver<'_, P>,
    view: &View,
    receiver: Receiver,
    run: &Run,
    direct: Direct,
) -> Place {
    let raster = &receiver.raster;
    let (step, clip) = match receiver.kind {
        ReceiverKind::Root => {
            let clip = resolver.folded_clip(run.clip);
            let clip = clip.map(|clip| clip.within(view.incoming_scissor));
            (run.host_delta, clip.unwrap_or(ClipArea::Empty))
        }
        ReceiverKind::Surface { boundary } => {
            (raster.translation, clip_below(resolver, run.clip, boundary))
        }
    };
    Place {
        delta: [direct.shift[0] + step[0], direct.shift[1] + step[1]],
        opacity: direct.opacity,
        clip: raster.clip(clip),
    }
}

/// Writes entries, and keeps track of the masks around the next one.
struct Pen {
    raster: Raster,
    entries: Vec<Entry>,
    /// The first entry that is not what it was before the current item.
    touched: usize,
    /// What the masks around the next entry leave, but for their round
    /// corners. Empty when nothing can show.
    masked: ClipArea,
    stencil: u8,
    /// The masks around the next entry, outermost first.
    applied: Vec<Applied>,
    /// Some mask began a layer, in the list so far.
    has_layer: bool,
}

struct Applied {
    owner: NodeKey,
    /// Drawn into the stencil, for its round corners.
    drawn: Option<Mask>,
    /// How it was before the mask.
    masked: ClipArea,
    stencil: u8,
    /// The entries around the layer that was begun for the mask.
    around: Option<Vec<Entry>>,
}

impl Pen {
    fn new(raster: Raster) -> Self {
        Self {
            raster,
            entries: Vec::new(),
            touched: 0,
            masked: ClipArea::Unclipped,
            stencil: 0,
            applied: Vec::new(),
            has_layer: false,
        }
    }

    fn draw(&mut self, run: &Run, command: CommandId, traits: &CommandTraits, place: &Place) {
        let clip = self.masked & place.clip;
        // Clipped to nothing it is left out whatever it permits: there is no
        // scissor for it.
        if clip == ClipArea::Empty {
            return;
        }
        // A scene's commands have no effects besides what they draw, so
        // nothing else can need one that is not seen.
        let unseen = traits.permits.contains(Permits::CULL)
            && placed(run, traits, place).is_some_and(|placed| self.raster.misses(placed, clip));
        if !unseen {
            let state = self.state(run, place, clip);
            self.entries.push(Entry::Draw(Draw { command, state }));
        }
    }

    /// Puts what follows inside of these masks and no others. Returns whether
    /// it was not already.
    fn enter(
        &mut self,
        masks: &[NodeKey],
        mut shape: impl FnMut(NodeKey) -> Option<Shape>,
    ) -> bool {
        let pairs = std::iter::zip(&self.applied, masks);
        let shared = pairs.take_while(|(applied, owner)| applied.owner == **owner);
        let shared = shared.count();
        if shared == self.applied.len() && shared == masks.len() {
            return false;
        }
        while self.applied.len() > shared {
            self.lift();
        }
        for &owner in &masks[shared..] {
            self.apply(owner, shape(owner));
        }
        true
    }

    fn apply(&mut self, owner: NodeKey, shape: Option<Shape>) {
        let mut applied = Applied {
            owner,
            drawn: None,
            masked: self.masked,
            stencil: self.stencil,
            around: None,
        };
        let Some(shape) = shape else {
            self.applied.push(applied);
            return;
        };
        self.masked = self.masked & shape.pixels;
        if self.masked == ClipArea::Empty || shape.clip.is_square() {
            self.applied.push(applied);
            return;
        }
        // The stencil counts no further. The rest goes into a layer whose
        // count begins again.
        if self.stencil == u8::MAX {
            applied.around = Some(std::mem::take(&mut self.entries));
            self.has_layer = true;
            self.stencil = 0;
        }
        let mask = Mask {
            owner,
            rect: shape.clip.rect,
            radii: shape.clip.radii,
            state: DrawState {
                placement: shape.placement,
                delta: shape.delta,
                opacity: 1.0,
                scissor: scissor(self.masked),
                stencil: self.stencil,
            },
        };
        self.stencil += 1;
        if self.entries.last() == Some(&Entry::PopMask(mask.at(self.stencil))) {
            // Nothing was drawn outside of it since.
            self.take_last();
        } else {
            self.entries.push(Entry::PushMask(mask));
        }
        applied.drawn = Some(mask);
        self.applied.push(applied);
    }

    /// Undoes the innermost mask.
    fn lift(&mut self) {
        let Some(applied) = self.applied.pop() else {
            return;
        };
        if let Some(mask) = applied.drawn {
            if self.entries.last() == Some(&Entry::PushMask(mask)) {
                // Nothing was drawn inside of it.
                self.take_last();
            } else {
                self.entries.push(Entry::PopMask(mask.at(self.stencil)));
            }
        }
        self.masked = applied.masked;
        self.stencil = applied.stencil;
        if let Some(around) = applied.around {
            let entries = std::mem::replace(&mut self.entries, around);
            if !entries.is_empty() {
                self.entries.push(Entry::Layer(Layer {
                    entries,
                    scissor: scissor(self.masked),
                    stencil: self.stencil,
                }));
            }
        }
    }

    fn take_last(&mut self) {
        self.entries.pop();
        self.touched = self.touched.min(self.entries.len());
    }

    /// Adds everything from the first touched entry on to `places`.
    fn note_places(&self, places: &mut Vec<usize>) {
        while places.pop_if(|place| *place >= self.touched).is_some() {}
        places.extend(self.touched..self.entries.len());
    }

    /// Whether anything of the surface shows.
    fn composite(&mut self, surface: &Surface) -> bool {
        let Ok(geometry) = surface.geometry else {
            return false;
        };
        let clip = self.masked & geometry.clip;
        if clip == ClipArea::Empty {
            return false;
        }
        let (source, destination) = (geometry.raster.source, geometry.destination);
        let scale = geometry.raster.scale;
        self.entries.push(Entry::Composite(Composite {
            target: surface.key,
            destination,
            quad: geometry.projection.quad(destination),
            source,
            origin: [
                (destination[0] - source[0]) * scale,
                (destination[1] - source[1]) * scale,
            ],
            opacity: surface.opacity,
            scissor: scissor(clip),
            stencil: self.stencil,
        }));
        true
    }

    fn state(&self, run: &Run, place: &Place, clip: ClipArea) -> DrawState {
        DrawState {
            placement: run.placement,
            delta: place.delta,
            opacity: place.opacity,
            scissor: scissor(clip),
            stencil: self.stencil,
        }
    }
}

impl Mask {
    fn at(self, stencil: u8) -> Self {
        Self {
            state: DrawState {
                stencil,
                ..self.state
            },
            ..self
        }
    }
}

/// Where the command lands, in logical pixels of the target.
fn placed(run: &Run, traits: &CommandTraits, place: &Place) -> Option<Bounds> {
    let bounds = traits.bounds?;
    let bounds = [bounds.x, bounds.y, bounds.width, bounds.height];
    moved(run.placement.apply(bounds)?, place.delta)
}

fn scissor(clip: ClipArea) -> Option<[u32; 4]> {
    match clip {
        ClipArea::Scissor(scissor) => Some(scissor),
        ClipArea::Unclipped | ClipArea::Empty => None,
    }
}
