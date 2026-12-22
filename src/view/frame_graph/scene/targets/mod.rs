//! Stage 3: the targets that show, their geometry, and what is drawn into
//! each.
//!
//! The root target and every isolated section are targets. A target that
//! nothing would be seen of is dead: nothing composites it and it has no
//! list. What cannot be drawn is left out and reported; the rest does not
//! depend on it.

pub(crate) mod draw;
mod lists;
mod masks;
mod projection;
pub(crate) mod raster;
pub(crate) mod retain;
mod surfaces;

use super::bounds::Bounds;
use super::isolate::{Isolation, SectionKey};
use super::resolve::properties::PropertySource;
use super::resolve::{Resolver, SegmentPlacement};
use super::view::View;
use super::{CommandId, Scene};
use lists::{Drawn, List, Receiver, ReceiverKind};
use raster::Raster;
use surfaces::Surface;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default)]
pub(crate) struct Targets {
    /// Drawn into the root target.
    pub root: Vec<Entry>,
    /// Every other target that shows, before the one that composites it.
    pub targets: Vec<Target>,
    pub dead: Vec<(SectionKey, DeadReason)>,
    /// Masks with only one end in their target. They are not drawn, and what
    /// was meant to be inside is not masked. Its clips still hold.
    pub unpaired_masks: Vec<CommandId>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Target {
    pub key: SectionKey,
    pub raster: Raster,
    pub entries: Vec<Entry>,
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
    PushMask(Draw),
    /// Draws the mask where the stencil equals [`DrawState::stencil`] and
    /// lowers it by one. No color.
    PopMask(Draw),
    Composite(Composite),
    Layer(Layer),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Draw {
    pub command: CommandId,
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

/// `resolver` and `view` are the ones the scene was isolated with.
pub(crate) fn plan<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &mut Resolver<'_, P>,
    view: &View,
    isolation: &Isolation,
) -> Targets {
    let runs = &isolation.runs;
    let root = Raster::root(view);
    let (root_items, mut surfaces) = surfaces::dissolve(isolation);
    surfaces::measure(scene, resolver, view, runs, &root, &mut surfaces);

    let mut drawn = vec![Drawn::Nothing; surfaces.len()];
    let mut entries = vec![Vec::new(); surfaces.len()];
    let mut unpaired_masks = Vec::new();
    let mut list = |receiver: Receiver<'_>, drawn: &mut [Drawn]| {
        let List {
            entries,
            unpaired_masks: unpaired,
        } = lists::list(scene, resolver, view, runs, &surfaces, receiver, drawn);
        unpaired_masks.extend(unpaired);
        entries
    };
    // What a target shows has its list first, so that nothing composites an
    // empty target.
    for (index, surface) in surfaces.iter().enumerate().rev() {
        let Ok(geometry) = &surface.geometry else {
            continue;
        };
        let receiver = Receiver {
            raster: &geometry.raster,
            items: &surface.items,
            kind: ReceiverKind::Surface {
                boundary: surface.boundary,
            },
        };
        entries[index] = list(receiver, &mut drawn);
        if !entries[index].is_empty() {
            drawn[index] = Drawn::Content;
        }
    }
    let root = list(
        Receiver {
            raster: &root,
            items: &root_items,
            kind: ReceiverKind::Root,
        },
        &mut drawn,
    );

    let fates = fates(&surfaces, &drawn);
    let mut targets = Targets {
        root,
        unpaired_masks,
        ..Targets::default()
    };
    for ((surface, fate), entries) in surfaces.iter().zip(fates).zip(entries).rev() {
        match fate {
            Ok(raster) => targets.targets.push(Target {
                key: surface.key,
                raster,
                entries,
            }),
            Err(reason) => targets.dead.push((surface.key, reason)),
        }
    }
    targets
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
