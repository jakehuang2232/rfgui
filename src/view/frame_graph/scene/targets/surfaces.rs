//! The targets a scene needs, before anything is put into them.
//!
//! What a target holds decides what its receiver holds, and what a receiver
//! shows decides how much of a large target is worth holding. So the way
//! goes down first, with what can be told without knowing any size, then up
//! with the sizes, and down again to drop what does not show.

use std::rc::Rc;

use super::DeadReason;
use super::projection::{Mapping, Projection, Shown};
use super::raster::{Raster, display_scale};
use crate::view::compositor::property_tree::ClipNodeId;
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::bounds::{Bounds, has_area, intersection, moved, union};
use crate::view::frame_graph::scene::isolate::{
    Decision, Isolation, Masks, Run, SectionEffect, SectionItem, SectionKey,
};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::view::View;

/// Any rectangle does where only a mapping counts, not what it maps.
const UNIT: Bounds = [0.0, 0.0, 1.0, 1.0];

/// What a target draws, with every section that is drawn directly dissolved
/// into it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub kind: ItemKind,
    /// Those around it in this target.
    pub masks: Masks,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ItemKind {
    /// Into [`Isolation::runs`].
    Run { run: usize, direct: Direct },
    /// Another target, by index.
    Surface(usize),
}

/// What the sections drawn directly around something leave to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Direct {
    pub shift: [f32; 2],
    pub opacity: f32,
}

/// An isolated section.
pub(super) struct Surface {
    pub key: SectionKey,
    /// The target it composites into; the root target when there is none.
    pub receiver: Option<usize>,
    pub boundary: Option<ClipNodeId>,
    pub items: Vec<Item>,
    pub mapping: Mapping,
    pub opacity: f32,
    /// As in the section.
    pub looks_behind: bool,
    pub geometry: Result<Geometry, DeadReason>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub raster: Raster,
    pub projection: Projection,
    /// Where it composites, in logical pixels of the receiver.
    pub destination: Bounds,
    /// What it composites under, in pixels of the receiver.
    pub clip: ClipArea,
}

impl Direct {
    const NOTHING: Self = Self {
        shift: [0.0; 2],
        opacity: 1.0,
    };

    /// Only translations and opacities are drawn directly.
    fn with(self, effect: SectionEffect) -> Self {
        match effect {
            SectionEffect::Opacity(opacity) => Self {
                opacity: self.opacity * opacity,
                ..self
            },
            SectionEffect::Transform { matrix, .. } => Self {
                shift: [
                    self.shift[0] + matrix.w_axis.x,
                    self.shift[1] + matrix.w_axis.y,
                ],
                ..self
            },
        }
    }
}

/// The root target's items and every other target, outer ones first.
pub(super) fn dissolve(isolation: &Isolation) -> (Vec<Item>, Vec<Surface>) {
    let sections = &isolation.sections;
    let mut surfaces = Vec::new();
    let mut indices = vec![0; sections.len()];
    let mut isolated = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if section.decision == Decision::Direct {
            continue;
        }
        indices[index] = surfaces.len();
        isolated.push(section);
        surfaces.push(Surface {
            key: section.key,
            receiver: None,
            boundary: section.boundary,
            items: Vec::new(),
            mapping: Mapping {
                effect: section.effect,
                host_delta: section.host_delta,
                shift: [0.0; 2],
            },
            opacity: match section.effect {
                SectionEffect::Opacity(opacity) => opacity,
                SectionEffect::Transform { .. } => 1.0,
            },
            looks_behind: section.looks_behind,
            geometry: Err(DeadReason::Empty),
        });
    }

    let mut flatten = |items: &[SectionItem], receiver: Option<usize>| {
        let mut flat = Vec::new();
        let mut open = vec![(items.iter(), Direct::NOTHING, None::<&Masks>)];
        while let Some((items, direct, around)) = open.last_mut() {
            let (direct, around) = (*direct, *around);
            // No section with a mask inside of it is drawn directly, so all
            // are around the outermost of those that are.
            let within = |own| Rc::clone(around.unwrap_or(own));
            match items.next() {
                None => {
                    open.pop();
                }
                Some(&SectionItem::Run(run)) => flat.push(Item {
                    kind: ItemKind::Run { run, direct },
                    masks: within(&isolation.runs[run].masks),
                }),
                Some(&SectionItem::Section(index)) => {
                    let section = &sections[index];
                    if section.decision == Decision::Direct {
                        let around = Some(around.unwrap_or(&section.masks));
                        open.push((section.items.iter(), direct.with(section.effect), around));
                        continue;
                    }
                    let surface: &mut Surface = &mut surfaces[indices[index]];
                    surface.receiver = receiver;
                    surface.mapping.shift = direct.shift;
                    surface.opacity *= direct.opacity;
                    if receiver.is_some() {
                        // The host moves what is in the root target only.
                        surface.mapping.host_delta = [0.0; 2];
                    }
                    flat.push(Item {
                        kind: ItemKind::Surface(indices[index]),
                        masks: within(&section.masks),
                    });
                }
            }
        }
        flat
    };
    let root = flatten(&isolation.items, None);
    let items: Vec<_> = isolated
        .iter()
        .enumerate()
        .map(|(index, section)| flatten(&section.items, Some(index)))
        .collect();
    for (surface, items) in surfaces.iter_mut().zip(items) {
        surface.items = items;
    }
    (root, surfaces)
}

/// Gives every surface its geometry, or the reason why it is not drawn.
pub(super) fn measure<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &mut Resolver<'_, P>,
    view: &View,
    runs: &[Run],
    root: &Raster,
    surfaces: &mut [Surface],
) {
    let views = look(resolver, view, root, surfaces);
    let mut sizes = vec![Err(DeadReason::Empty); surfaces.len()];
    for index in (0..surfaces.len()).rev() {
        let surface = &surfaces[index];
        let bounds = content_bounds(scene, runs, surface, &views[index], &sizes);
        sizes[index] = bounds.and_then(|bounds| size(surface, &views[index], view, bounds));
    }
    for index in 0..surfaces.len() {
        surfaces[index].geometry = sizes[index].and_then(|(raster, projection)| {
            let surface = &surfaces[index];
            if surface.opacity == 0.0 {
                return Err(DeadReason::Transparent);
            }
            let (receiver, clip) = match surface.receiver {
                None => (*root, root_clip(resolver, view, surface)),
                Some(outer) => {
                    let outer = &surfaces[outer];
                    let raster = outer.geometry.map_err(|_| DeadReason::Receiver)?.raster;
                    let clip = clip_below(resolver, surface.boundary, outer.boundary);
                    (raster, clip)
                }
            };
            let destination = receiver
                .place(projection.destination)
                .ok_or(DeadReason::NoPlace)?;
            let clip = receiver.clip(clip);
            if clip == ClipArea::Empty {
                return Err(DeadReason::Clipped);
            }
            if receiver.misses(destination, clip) {
                return Err(DeadReason::Outside);
            }
            Ok(Geometry {
                raster,
                projection,
                destination,
                clip,
            })
        });
    }
}

/// What is known of a surface before its size.
struct Outlook {
    scale: f32,
    /// By the receiver.
    shown: Shown,
    /// The part of the surface's own content that amounts to, if anything
    /// bounds it.
    visible: Option<Bounds>,
}

fn look<P: PropertySource>(
    resolver: &mut Resolver<'_, P>,
    view: &View,
    root: &Raster,
    surfaces: &[Surface],
) -> Vec<Outlook> {
    let mut views = Vec::<Outlook>::with_capacity(surfaces.len());
    for surface in surfaces {
        let (receiver_scale, receiver_shows, clip) = match surface.receiver {
            None => {
                let clip = root_clip(resolver, view, surface);
                (view.scale, Some(root.source), clip)
            }
            Some(outer) => {
                // The clips from the receiver's boundary on are in what is
                // visible of it. They do not move with it.
                let clip = clip_below(resolver, surface.boundary, surfaces[outer].boundary);
                (views[outer].scale, views[outer].visible, clip)
            }
        };
        let shown = match (clip, receiver_shows) {
            (ClipArea::Empty, _) => Shown::Nothing,
            (ClipArea::Unclipped, None) => Shown::Anything,
            (ClipArea::Unclipped, Some(shows)) => Shown::Within(shows),
            (ClipArea::Scissor(clip), shows) => {
                let clip = clip.map(|value| value as f32);
                Shown::Within(shows.map_or(clip, |shows| intersection(clip, shows)))
            }
        };
        let mapping = &surface.mapping;
        let within = match shown {
            Shown::Anything => None,
            Shown::Within(within) => Some(within),
            Shown::Nothing => Some([0.0; 4]),
        };
        let visible = within.map(|within| mapping.read(UNIT, mapping.project(UNIT), within));
        let matrix = match mapping.effect {
            SectionEffect::Transform { matrix, .. } => Some(matrix),
            SectionEffect::Opacity(_) => None,
        };
        views.push(Outlook {
            scale: display_scale(receiver_scale, matrix, view.scale),
            shown,
            visible: visible.filter(|visible| visible.iter().all(|value| value.is_finite())),
        });
    }
    views
}

type Size = Result<(Raster, Projection), DeadReason>;

fn size(surface: &Surface, outlook: &Outlook, view: &View, content: Bounds) -> Size {
    let whole = Raster::new(content, outlook.scale).ok_or(DeadReason::NoSize)?;
    let window = if whole.needs_window(view) {
        let window = surface
            .mapping
            .window(content, outlook.shown, outlook.scale);
        window.filter(|&window| Raster::new(window, outlook.scale).is_some())
    } else {
        None
    };
    let held = window.unwrap_or(content);
    let raster = Raster::fitted(held, outlook.scale, view.max_texture_dimension);
    let projection = surface.mapping.project(held);
    Ok((
        raster.ok_or(DeadReason::NoSize)?,
        projection.ok_or(DeadReason::NoPlace)?,
    ))
}

/// Everything the surface draws, whether or not it can be seen, in the order
/// it is drawn: rounding makes the order matter.
fn content_bounds<C>(
    scene: &Scene<C>,
    runs: &[Run],
    surface: &Surface,
    outlook: &Outlook,
    sizes: &[Size],
) -> Result<Bounds, DeadReason> {
    let mut all = Extent::default();
    // Consecutive runs come together before anything else.
    let mut stretch = Extent::default();
    for item in &surface.items {
        match item.kind {
            ItemKind::Run { run, direct } => {
                stretch.extend(run_bounds(scene, &runs[run], direct, outlook));
            }
            ItemKind::Surface(inner) => {
                all.merge(std::mem::take(&mut stretch));
                if let Ok((_, projection)) = sizes[inner] {
                    all.extend([moved(projection.destination, [0.0; 2])]);
                }
            }
        }
    }
    all.merge(stretch);
    match all {
        Extent { lost: true, .. } => Err(DeadReason::NoSize),
        Extent { bounds, .. } => bounds.ok_or(DeadReason::Empty),
    }
}

fn run_bounds<C>(
    scene: &Scene<C>,
    run: &Run,
    direct: Direct,
    outlook: &Outlook,
) -> impl Iterator<Item = Option<Bounds>> {
    let mut last = None;
    let commands = run.commands.iter().filter_map(|&id| scene.command(id));
    commands.filter_map(move |command| {
        let Some(bounds) = command.traits.bounds else {
            // It may draw anywhere, and that is all that is seen of it.
            return outlook.visible.filter(|&seen| has_area(seen)).map(Some);
        };
        // The commands of a segment often share their bounds. Adding the
        // same bounds twice can round to others.
        if last.replace(bounds) == Some(bounds) {
            return None;
        }
        let bounds = [bounds.x, bounds.y, bounds.width, bounds.height];
        let placed = run.placement.apply(bounds);
        let placed = placed.and_then(|placed| moved(placed, direct.shift));
        placed.is_none_or(has_area).then_some(placed)
    })
}

#[derive(Default)]
struct Extent {
    bounds: Option<Bounds>,
    /// Something in it is not finite.
    lost: bool,
}

impl Extent {
    fn extend(&mut self, bounds: impl IntoIterator<Item = Option<Bounds>>) {
        for bounds in bounds {
            let sum = match (self.bounds, bounds) {
                (Some(all), Some(bounds)) => union(all, bounds),
                (None, bounds) => bounds,
                (Some(_), None) => None,
            };
            match sum {
                Some(sum) => self.bounds = Some(sum),
                None => self.lost = true,
            }
        }
    }

    fn merge(&mut self, other: Self) {
        self.lost |= other.lost;
        self.extend(other.bounds.map(Some));
    }
}

fn root_clip<P: PropertySource>(
    resolver: &mut Resolver<'_, P>,
    view: &View,
    surface: &Surface,
) -> ClipArea {
    // A chain that does not resolve has kept its segments out already.
    resolver
        .folded_clip(surface.boundary)
        .map_or(ClipArea::Empty, |clip| {
            clip.moved(surface.mapping.host_delta)
                .within(view.incoming_scissor)
        })
}

/// What the clips strictly below `boundary` leave.
pub(super) fn clip_below<P: PropertySource>(
    resolver: &mut Resolver<'_, P>,
    leaf: Option<ClipNodeId>,
    boundary: Option<ClipNodeId>,
) -> ClipArea {
    let clip = resolver.folded_clip_below(leaf, boundary);
    clip.map_or(ClipArea::Empty, |clip| clip.area)
}
