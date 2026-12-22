//! What is drawn into one target, in order.

use std::rc::Rc;

use super::masks::{self, Masks};
use super::raster::Raster;
use super::surfaces::{Direct, Item, Surface, clip_below};
use super::{Composite, Draw, DrawState, Entry, EntryList, Layer, ListChange};
use crate::view::base_component::{Rect, exact_logical_scissor_for_rect};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::bounds::{Bounds, moved};
use crate::view::frame_graph::scene::isolate::{ChangedRuns, Run};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, CommandTraits, MaskEdge, Scene};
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
    pub entries: EntryList,
    pub unpaired_masks: Vec<CommandId>,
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
    /// It opens or closes a mask, or is not inside of the same ones as what
    /// comes before it. So it can take away the entry before it. Or its
    /// entries went into a [`Layer`].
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
        let is_unchanged = |old: &KeptList, index: usize| match (old.items.get(index), items[index])
        {
            (
                Some(Item::Run { run, direct }),
                Item::Run {
                    run: at,
                    direct: by,
                },
            ) => (*run, *direct) == (at, by) && !self.changed.has(at),
            _ => false,
        };
        let old = old.filter(|old| old.receiver == receiver);
        let old = match old {
            Some(old)
                if old.items.len() == items.len()
                    && (0..items.len()).all(|index| is_unchanged(&old, index)) =>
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

        let mut masks = None;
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
            let has_new_masks = match *item {
                Item::Run { run, .. } => pen.enter(&self.runs[run].escaped),
                Item::Surface(index) => {
                    drawn[index] == Drawn::Content && pen.enter(&self.surfaces[index].escaped)
                }
            };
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
            let is_masking = match *item {
                Item::Run { run, direct } => {
                    let run = &self.runs[run];
                    let place = place(resolver, self.view, receiver, run, direct);
                    self.draw_run(run, &place, receiver.kind, &items, &mut masks, &mut pen)
                }
                Item::Surface(index) => {
                    if drawn[index] == Drawn::Content && pen.composite(&self.surfaces[index]) {
                        drawn[index] = Drawn::Shown;
                    }
                    false
                }
            };
            if is_masking || has_new_masks || pen.has_layer {
                mark.kind = MarkKind::Masks;
            }
            mark.end = pen.entries.len();
            are_aligned &= kept.is_some_and(|(kept, ..)| kept.end == mark.end);
            if are_aligned {
                while places.pop_if(|place| *place >= pen.touched).is_some() {}
                places.extend(pen.touched..mark.end);
            }
            marks.push(mark);
        }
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
            entries: EntryList {
                entries: Rc::new(pen.entries),
                change,
            },
            unpaired_masks: masks.map_or_else(Vec::new, |masks| masks.unpaired),
        }
    }

    /// Returns whether any command of the run is a mask. `masks` are those of
    /// all `items`, once one is needed.
    fn draw_run(
        &self,
        run: &Run,
        place: &Place,
        receiver: ReceiverKind,
        items: &[Item],
        masks: &mut Option<Masks>,
        pen: &mut Pen,
    ) -> bool {
        let mut is_masking = false;
        for &command in run.commands.iter() {
            let Some(found) = self.scene.command(command) else {
                continue;
            };
            let traits = &found.traits;
            let Some(edge) = traits.mask else {
                pen.draw(run, command, traits, place);
                continue;
            };
            is_masking = true;
            let masks = masks.get_or_insert_with(|| masks::pair(self.scene, self.runs, items));
            if !masks.paired.contains(&command) {
                continue;
            }
            match edge {
                MaskEdge::Push => {
                    let owner = self
                        .scene
                        .groups(run.segment)
                        .and_then(|groups| groups.snap);
                    pen.masks.push(Mask {
                        owner: owner.map(|owner| owner.0),
                        shape: pen.shape(receiver, run, traits, place),
                        command,
                        state: pen.state(run, place, ClipArea::Unclipped),
                    });
                    pen.apply(pen.masks.len() - 1);
                }
                MaskEdge::Pop => pen.pop_mask(run, command, place),
            }
        }
        is_masking
    }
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
    /// What the applied masks leave. Empty when nothing can show.
    masked: ClipArea,
    stencil: u8,
    /// The masks that have begun and not ended yet, outermost first.
    masks: Vec<Mask>,
    /// Those of them the next entry is inside of, in the same order.
    applied: Vec<Applied>,
    /// Some mask began a layer, in the list so far.
    has_layer: bool,
}

struct Mask {
    owner: Option<NodeKey>,
    /// The pixels it touches.
    shape: ClipArea,
    /// Its first end. The scissor and the stencil are up to where it is drawn.
    command: CommandId,
    state: DrawState,
}

/// How it was before the mask.
struct Applied {
    /// Into [`Pen::masks`].
    mask: usize,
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
            masks: Vec::new(),
            applied: Vec::new(),
            has_layer: false,
        }
    }

    /// Masks narrow only what has no clip of its own. For the rest their
    /// stencil is enough.
    fn clip(&self, own: ClipArea) -> ClipArea {
        match (self.masked, own) {
            (ClipArea::Empty, _) | (_, ClipArea::Empty) => ClipArea::Empty,
            (masked, ClipArea::Unclipped) => masked,
            (_, own) => own,
        }
    }

    fn draw(&mut self, run: &Run, command: CommandId, traits: &CommandTraits, place: &Place) {
        let clip = self.clip(place.clip);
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

    /// The pixels a mask touches.
    fn shape(
        &self,
        receiver: ReceiverKind,
        run: &Run,
        traits: &CommandTraits,
        place: &Place,
    ) -> ClipArea {
        if traits.bounds.is_none() {
            return ClipArea::Unclipped;
        }
        let Some([x, y, width, height]) = placed(run, traits, place) else {
            return ClipArea::Empty;
        };
        match receiver {
            // On whole logical pixels like every other scissor there, which
            // also leaves room for a smoothed edge.
            ReceiverKind::Root => {
                let rect = Rect {
                    x,
                    y,
                    width,
                    height,
                };
                let shape = exact_logical_scissor_for_rect(rect);
                self.raster
                    .clip(shape.map_or(ClipArea::Empty, ClipArea::Scissor))
            }
            ReceiverKind::Surface { .. } => self.raster.pixels([x, y, width, height]),
        }
    }

    /// Applies the open masks but those of the `escaped` owners. Returns
    /// whether these are other ones than before.
    fn enter(&mut self, escaped: &[NodeKey]) -> bool {
        if escaped.is_empty() && self.applied.len() == self.masks.len() {
            return false;
        }
        let applies = |mask: &Mask| mask.owner.is_none_or(|owner| !escaped.contains(&owner));
        let masks = self.masks.iter().enumerate();
        let wanted = masks.filter_map(|(index, mask)| applies(mask).then_some(index));
        let wanted: Vec<_> = wanted.collect();
        let pairs = std::iter::zip(&self.applied, &wanted);
        let shared = pairs.take_while(|(applied, wanted)| applied.mask == **wanted);
        let shared = shared.count();
        if shared == self.applied.len() && shared == wanted.len() {
            return false;
        }
        while self.applied.len() > shared {
            self.lift(None);
        }
        for &index in &wanted[shared..] {
            self.apply(index);
        }
        true
    }

    /// Everything from here on is inside of the mask.
    fn apply(&mut self, index: usize) {
        let mask = &self.masks[index];
        let (command, state) = (mask.command, mask.state);
        let mut applied = Applied {
            mask: index,
            masked: self.masked,
            stencil: self.stencil,
            around: None,
        };
        self.masked = match mask.shape {
            ClipArea::Unclipped => self.masked,
            ClipArea::Scissor(shape) => self.masked.intersect(shape),
            ClipArea::Empty => ClipArea::Empty,
        };
        if self.masked == ClipArea::Empty {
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
        self.applied.push(applied);
        let lifted = |entry: &Entry| matches!(entry, Entry::PopMask(it) if it.command == command);
        if self.entries.last().is_some_and(lifted) {
            // Nothing was drawn outside of it since.
            self.take_last();
        } else {
            let state = self.placed_state(state);
            self.entries.push(Entry::PushMask(Draw { command, state }));
        }
        self.stencil += 1;
    }

    /// Undoes the last mask that is applied, with `end` or else by drawing
    /// its first end again.
    fn lift(&mut self, end: Option<Draw>) {
        let Some(before) = self.applied.pop() else {
            return;
        };
        if self.masked != ClipArea::Empty {
            if matches!(self.entries.last(), Some(Entry::PushMask(_))) {
                // Nothing was drawn under it.
                self.take_last();
            } else {
                let mask = &self.masks[before.mask];
                let Draw { command, state } = end.unwrap_or(Draw {
                    command: mask.command,
                    state: mask.state,
                });
                let state = self.placed_state(state);
                self.entries.push(Entry::PopMask(Draw { command, state }));
            }
        }
        self.masked = before.masked;
        self.stencil = before.stencil;
        if let Some(around) = before.around {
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

    fn pop_mask(&mut self, run: &Run, command: CommandId, place: &Place) {
        let Some(last) = self.masks.len().checked_sub(1) else {
            return;
        };
        if self.applied.last().is_some_and(|it| it.mask == last) {
            let state = self.state(run, place, self.masked);
            self.lift(Some(Draw { command, state }));
        }
        self.masks.pop();
    }

    fn take_last(&mut self) {
        self.entries.pop();
        self.touched = self.touched.min(self.entries.len());
    }

    /// The state of a mask that is drawn now.
    fn placed_state(&self, state: DrawState) -> DrawState {
        DrawState {
            scissor: scissor(self.masked),
            stencil: self.stencil,
            ..state
        }
    }

    /// Whether anything of the surface shows.
    fn composite(&mut self, surface: &Surface) -> bool {
        let Ok(geometry) = surface.geometry else {
            return false;
        };
        let clip = self.clip(geometry.clip);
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
