//! What is drawn into one target, in order.

use super::masks::{self, Masks};
use super::raster::Raster;
use super::surfaces::{Direct, Item, Surface, clip_below};
use super::{Composite, Draw, DrawState, Entry, Layer};
use crate::view::base_component::{Rect, exact_logical_scissor_for_rect};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::bounds::{Bounds, moved};
use crate::view::frame_graph::scene::isolate::Run;
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, CommandTraits, MaskEdge, Scene};
use crate::view::frame_graph::schedule::command::Permits;

/// What a list is made for.
#[derive(Clone, Copy)]
pub(super) struct Receiver<'a> {
    pub raster: &'a Raster,
    pub items: &'a [Item],
    pub kind: ReceiverKind,
}

#[derive(Clone, Copy)]
pub(super) enum ReceiverKind {
    Root,
    /// Clipped at the boundary when it composites, not inside.
    Surface {
        boundary: Option<ClipNodeId>,
    },
}

pub(super) struct List {
    pub entries: Vec<Entry>,
    pub unpaired_masks: Vec<CommandId>,
}

/// `drawn` holds, for every surface, whether it has anything to show, and
/// takes note of the ones the list shows.
pub(super) fn list<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &mut Resolver<'_, P>,
    view: &View,
    runs: &[Run],
    surfaces: &[Surface],
    receiver: Receiver<'_>,
    drawn: &mut [Drawn],
) -> List {
    let Masks { paired, unpaired } = masks::pair(scene, runs, receiver.items);
    let mut pen = Pen::new(*receiver.raster);
    for item in receiver.items {
        match *item {
            Item::Run { run, direct } => {
                let run = &runs[run];
                let place = place(resolver, view, receiver, run, direct);
                for &command in &run.commands {
                    let Some(traits) = scene.command(command).map(|found| found.traits) else {
                        continue;
                    };
                    match traits.mask {
                        None => pen.draw(run, command, &traits, &place),
                        Some(_) if !paired.contains(&command) => {}
                        Some(MaskEdge::Push) => {
                            let shape = pen.shape(receiver.kind, run, &traits, &place);
                            pen.push_mask(run, command, shape, &place);
                        }
                        Some(MaskEdge::Pop) => pen.pop_mask(run, command, &place),
                    }
                }
            }
            Item::Surface(index) => {
                if drawn[index] == Drawn::Content && pen.composite(&surfaces[index]) {
                    drawn[index] = Drawn::Shown;
                }
            }
        }
    }
    List {
        entries: pen.entries,
        unpaired_masks: unpaired,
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
    receiver: Receiver<'_>,
    run: &Run,
    direct: Direct,
) -> Place {
    let raster = receiver.raster;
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
    /// What the masks leave. Empty when nothing can show.
    masked: ClipArea,
    stencil: u8,
    open: Vec<OpenMask>,
}

/// How it was before the mask.
struct OpenMask {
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
            masked: ClipArea::Unclipped,
            stencil: 0,
            open: Vec::new(),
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

    fn push_mask(&mut self, run: &Run, command: CommandId, shape: ClipArea, place: &Place) {
        let around = OpenMask {
            masked: self.masked,
            stencil: self.stencil,
            around: None,
        };
        self.masked = match shape {
            ClipArea::Unclipped => self.masked,
            ClipArea::Scissor(shape) => self.masked.intersect(shape),
            ClipArea::Empty => ClipArea::Empty,
        };
        self.open.push(around);
        if self.masked == ClipArea::Empty {
            return;
        }
        // The stencil counts no further. The rest goes into a layer whose
        // count begins again.
        if self.stencil == u8::MAX
            && let Some(mask) = self.open.last_mut()
        {
            mask.around = Some(std::mem::take(&mut self.entries));
            self.stencil = 0;
        }
        let state = self.state(run, place, self.masked);
        self.entries.push(Entry::PushMask(Draw { command, state }));
        self.stencil += 1;
    }

    fn pop_mask(&mut self, run: &Run, command: CommandId, place: &Place) {
        let Some(before) = self.open.pop() else {
            return;
        };
        if self.masked != ClipArea::Empty {
            if matches!(self.entries.last(), Some(Entry::PushMask(_))) {
                // Nothing was drawn under it.
                self.entries.pop();
            } else {
                let state = self.state(run, place, self.masked);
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
