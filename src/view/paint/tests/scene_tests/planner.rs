//! The new targets against the planner they take over from, bit for bit.
//!
//! Two things are left out of the new lists that the planner still plans:
//! what is clipped or lies outside its target, and targets that nothing would
//! be seen of. Each has to be shown to be unseen here.

use rustc_hash::FxHashMap;

use super::*;
use crate::view::base_component::exact_logical_scissor_for_rect;
use crate::view::frame_graph::scene::CommandId;
use crate::view::frame_graph::scene::isolate::{Decision, Isolation, LayerGroup, Section, isolate};
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::clip::ClipArea;
use crate::view::frame_graph::scene::targets::{Composite, DeadReason, Draw, Entry, Targets, plan};
use crate::view::frame_graph::scene::view::View;
use crate::view::paint::compiler::{
    ArtifactSurfaceCompositeGeometryStamp as Stamp, ArtifactSurfaceRasterPlanError,
    ArtifactSurfaceResolvedClip, ChunkTranslation, PreparedArtifactSurfaceRasterStep,
    RetainedSurfaceRasterRole,
};
use crate::view::paint::scene_adapter::artifact_properties::ArtifactProperties;
use crate::view::paint::scene_adapter::traits::fades_exactly;
use crate::view::render_pass::render_target::{
    GraphicsPassScissor, resolve_graphics_pass_scissor_to_target_physical,
};

pub(super) const MAX_TEXTURE: u32 = 8192;

/// Both plans of one artifact, in the same surroundings.
pub(super) struct Plans {
    pub old: PreparedArtifactSurfaceRasterPlan,
    pub isolation: Isolation,
    pub new: Targets,
    view: View,
    /// The chunk each command came from, and its index there.
    origins: FxHashMap<CommandId, (PaintChunkId, usize)>,
}

pub(super) fn view(scale: f32, host_offset: [f32; 2], incoming: Option<[u32; 4]>) -> View {
    View {
        scale,
        host_offset,
        incoming_scissor: incoming,
        target_size: [420.0, 360.0].map(|size| (size * scale) as u32),
        max_texture_dimension: MAX_TEXTURE,
    }
}

impl Plans {
    /// `None` when the planner is no measure:
    ///
    /// - It gives up on the frame when rounding moves the start of a target
    ///   across the edge of a pixel. The new targets have to be there all the
    ///   same.
    /// - It loses the outer one of two translations around an opacity when it
    ///   folds the inner one.
    pub(super) fn new(label: &str, artifact: &PaintArtifact, view: View) -> Option<Self> {
        let context = ArtifactSurfaceRasterContext::new(
            view.scale,
            wgpu::TextureFormat::Bgra8Unorm,
            view.host_offset,
            view.incoming_scissor,
            view.target_size,
            view.max_texture_dimension,
            u64::MAX,
        );
        let old = prepare_artifact_surface_raster_plan(artifact.clone(), context.unwrap());

        let adapter = resolve_tests::adapted(artifact);
        let scene = adapter.scene();
        let properties = ArtifactProperties::new(artifact);
        let mut resolver = Resolver::new(&properties, scene.snap_chain(), view.scale);
        let isolation = isolate(scene, &mut resolver, &view, fades_exactly);
        assert_eq!(isolation.excluded, [], "{label}");
        let new = plan(scene, &mut resolver, &view, &isolation);
        assert_eq!(new.unpaired_masks, [], "{label}");
        let old = match old {
            Ok(old) => old,
            Err(ArtifactSurfaceRasterPlanError::InvalidRasterOrigin(_)) => {
                let lost = new.dead.iter().find(|dead| dead.1 == DeadReason::NoSize);
                assert_eq!(lost, None, "{label}");
                return None;
            }
            Err(error) => panic!("{label}: {error:?}"),
        };
        if folds_inside_a_transform(&isolation) {
            return None;
        }
        Some(Self {
            old,
            isolation,
            new,
            view,
            origins: origins(artifact, scene),
        })
    }
}

fn folds_inside_a_transform(isolation: &Isolation) -> bool {
    let sections = &isolation.sections;
    let is_transform = |section: &Section| matches!(section.key.group, LayerGroup::Transform(_));
    sections.iter().any(|section| {
        let outer = |section: &Section| section.parent.map(|parent| &sections[parent]);
        is_transform(section)
            && section.decision == Decision::Direct
            && std::iter::successors(outer(section), |&at| outer(at)).any(is_transform)
    })
}

fn origins(
    artifact: &PaintArtifact,
    scene: &Scene<PaintOp>,
) -> FxHashMap<CommandId, (PaintChunkId, usize)> {
    let mut origins = FxHashMap::default();
    let mut chunks = artifact.chunks.iter();
    let mut current = None;
    for item in scene.paint_order() {
        match item {
            // Only a frame of one chunk splits it, and then counts on.
            OrderItem::Segment(_) => {
                current = chunks.next().map(|chunk| (chunk.id, 0)).or(current);
            }
            OrderItem::Command(id) => {
                let (_, index) = current.as_mut().unwrap();
                *index += 1;
                origins.insert(id, current.map(|(chunk, next)| (chunk, next - 1)).unwrap());
            }
        }
    }
    origins
}

type OldNode = PreparedArtifactSurfaceRasterNode;
type OldStep = PreparedArtifactSurfaceRasterStep;

/// The target both sides are at, and the child masks around the next step.
struct Receiver {
    scale: f32,
    size: [u32; 2],
    is_root: bool,
    masks: Vec<ClipArea>,
}

/// Returns whether there was something to compare with.
pub(super) fn assert_same_targets(label: &str, artifact: &PaintArtifact, view: View) -> bool {
    let label = format!("{label} in {view:?}");
    let Some(plans) = Plans::new(&label, artifact, view) else {
        return false;
    };
    let steps = plans.old.roots().iter().flat_map(|root| root.steps());
    let root = Receiver {
        scale: view.scale,
        size: view.target_size,
        is_root: true,
        masks: Vec::new(),
    };
    plans.assert_same_list(&label, steps, &plans.new.root, root);
    true
}

impl Plans {
    fn assert_same_list<'a>(
        &self,
        label: &str,
        steps: impl IntoIterator<Item = &'a OldStep>,
        entries: &[Entry],
        mut receiver: Receiver,
    ) {
        let mut entries = entries.iter().peekable();
        for step in steps {
            match step {
                OldStep::ArtifactSpan(span) => {
                    for chunk in span.chunks() {
                        self.assert_same_chunk(label, chunk, &mut entries, &mut receiver);
                    }
                }
                OldStep::NestedSurface(id) => {
                    let node = &self.old.nodes()[id.index()];
                    let next = entries.next_if(|entry| match entry {
                        Entry::Composite(composite) => is_same_target(node, composite),
                        _ => false,
                    });
                    if let Some(Entry::Composite(composite)) = next {
                        self.assert_same_composite(label, node, composite, &receiver);
                    } else {
                        let unseen = self.is_unseen(node, &receiver);
                        assert!(unseen, "{label}: {:?} is missing", node.identity());
                    }
                }
            }
        }
        assert_eq!(entries.next(), None, "{label}");
        assert_eq!(receiver.masks, [], "{label}");
    }

    fn assert_same_chunk<'a>(
        &self,
        label: &str,
        chunk: &PreparedArtifactSurfaceRasterChunk,
        entries: &mut std::iter::Peekable<impl Iterator<Item = &'a Entry>>,
        receiver: &mut Receiver,
    ) {
        let id = chunk.source().id;
        let label = format!("{label}: {id:?}");
        let mut next = |index: usize| {
            entries.next_if(|entry| match entry {
                Entry::Draw(draw) | Entry::PushMask(draw) | Entry::PopMask(draw) => {
                    self.origins[&draw.command] == (id, index)
                }
                _ => false,
            })
        };
        if id.slot == RETAINED_CHILD_MASK_SLOT {
            let opens = id.phase == PaintNodePhase::BeforeChildren;
            if opens {
                receiver.push_mask(chunk);
            }
            // Missing at one end, it is missing at the other: the stencil of
            // everything between them is compared.
            if let Some(entry) = next(0) {
                let (Entry::PushMask(draw) | Entry::PopMask(draw)) = entry else {
                    panic!("{label}: {entry:?}");
                };
                assert_eq!(matches!(entry, Entry::PushMask(_)), opens, "{label}");
                assert_same_place(&label, chunk, draw);
                let depth = receiver.masks.len() - usize::from(opens);
                assert_eq!(usize::from(draw.state.stencil), depth, "{label}");
                assert_eq!(draw.state.scissor, receiver.scissor(ClipArea::Unclipped));
            }
            if !opens {
                receiver.masks.pop();
            }
            return;
        }
        for (index, op) in chunk.ops().iter().enumerate() {
            let clip = self.clip_of(chunk, index, receiver);
            let Some(entry) = next(index) else {
                let unseen =
                    receiver.misses(chunk.localized_bounds_bits().map(f32::from_bits), clip);
                assert!(unseen, "{label}: command {index} is missing");
                continue;
            };
            let Entry::Draw(draw) = entry else {
                panic!("{label}: {entry:?}");
            };
            assert_same_place(&label, chunk, draw);
            assert_eq!(draw.state.scissor, receiver.scissor(clip), "{label}");
            assert_eq!(usize::from(draw.state.stencil), receiver.masks.len());
            // In a target the planner has taken the opacity out of its ops.
            if let (true, PaintOp::DrawRect(op)) = (receiver.is_root, op) {
                assert_eq!(draw.state.opacity, op.params.opacity, "{label}");
            }
        }
    }

    fn assert_same_composite(
        &self,
        label: &str,
        node: &OldNode,
        composite: &Composite,
        receiver: &Receiver,
    ) {
        let label = format!("{label} > {:?}", node.identity().role);
        let mut targets = self.new.targets.iter();
        let target = targets.find(|target| target.key == composite.target);
        let target = target.unwrap();
        let old = node.target();
        assert_eq!(
            target.raster.size,
            [old.color.width(), old.color.height()],
            "{label}"
        );
        let scale = target.raster.scale;
        assert_eq!(scale.to_bits(), old.scale_factor_bits, "{label}");
        assert_eq!(target.raster.source, composite.source, "{label}");
        let clip = receiver.clip(node.geometry().resolved_receiver_clip());
        assert_eq!(composite.scissor, receiver.scissor(clip), "{label}");
        assert_eq!(usize::from(composite.stencil), receiver.masks.len());
        match node.geometry() {
            Stamp::Transform {
                destination_bounds_bits,
                quad_offset_bits,
                ..
            } => {
                let [x, y, ..] = destination_bounds_bits.map(f32::from_bits);
                let quad = quad_offset_bits.map(|corner| {
                    let [dx, dy] = corner.map(f32::from_bits);
                    [x + dx, y + dy]
                });
                assert_eq!(composite.quad, Some(quad), "{label}");
                assert_eq!(composite.opacity, 1.0, "{label}");
            }
            Stamp::Effect { opacity_bits, .. } => {
                assert_eq!(composite.quad, None, "{label}");
                assert_eq!(composite.opacity.to_bits(), opacity_bits, "{label}");
            }
            Stamp::ScrollContent { .. } => panic!("{label}: scrolls are drawn directly"),
        }
        let inside = Receiver {
            scale,
            size: target.raster.size,
            is_root: false,
            masks: Vec::new(),
        };
        self.assert_same_list(&label, node.steps(), &target.entries, inside);
    }

    fn clip_of(
        &self,
        chunk: &PreparedArtifactSurfaceRasterChunk,
        index: usize,
        receiver: &Receiver,
    ) -> ClipArea {
        let (shadows, clip) = chunk.clip_schedule_for_test();
        if shadows.is_some_and(|shadows| index < shadows) {
            // Outer shadows are clipped by the surroundings only.
            let incoming = self.view.incoming_scissor.map(GraphicsPassScissor::Logical);
            return incoming.map_or(ClipArea::Unclipped, |clip| {
                receiver.clip(ArtifactSurfaceResolvedClip::Scissor(clip))
            });
        }
        receiver.clip(clip)
    }

    /// Whether nothing the planner composites here can be seen.
    fn is_unseen(&self, node: &OldNode, receiver: &Receiver) -> bool {
        let geometry = node.geometry();
        let destination = destination(geometry);
        if receiver.misses(
            destination,
            receiver.clip(geometry.resolved_receiver_clip()),
        ) {
            return true;
        }
        let mut inside = Receiver {
            scale: f32::from_bits(node.target().scale_factor_bits),
            size: [node.target().color.width(), node.target().color.height()],
            is_root: false,
            masks: Vec::new(),
        };
        node.steps().iter().all(|step| match step {
            OldStep::NestedSurface(id) => self.is_unseen(&self.old.nodes()[id.index()], &inside),
            OldStep::ArtifactSpan(span) => span.chunks().iter().all(|chunk| {
                let id = chunk.source().id;
                if id.slot == RETAINED_CHILD_MASK_SLOT {
                    if id.phase == PaintNodePhase::BeforeChildren {
                        inside.push_mask(chunk);
                    } else {
                        inside.masks.pop();
                    }
                    return true;
                }
                let bounds = chunk.localized_bounds_bits().map(f32::from_bits);
                (0..chunk.ops().len())
                    .all(|index| inside.misses(bounds, self.clip_of(chunk, index, &inside)))
            }),
        })
    }
}

fn is_same_target(node: &OldNode, composite: &Composite) -> bool {
    let identity = node.identity();
    let group = match composite.target.group {
        LayerGroup::Transform(id) => (id.0, RetainedSurfaceRasterRole::Transform),
        LayerGroup::Effect(id) => (id.0, RetainedSurfaceRasterRole::PropertyEffect),
    };
    // The same group can have another section right after this one.
    let source = node.target().source_bounds_bits.map(f32::from_bits);
    group == (identity.boundary_root, identity.role)
        && composite.source == source
        && composite.destination == destination(node.geometry())
}

fn destination(geometry: Stamp) -> [f32; 4] {
    let (Stamp::Transform {
        destination_bounds_bits,
        ..
    }
    | Stamp::Effect {
        destination_bounds_bits,
        ..
    }
    | Stamp::ScrollContent {
        destination_bounds_bits,
        ..
    }) = geometry;
    destination_bounds_bits.map(f32::from_bits)
}

fn assert_same_place(label: &str, chunk: &PreparedArtifactSurfaceRasterChunk, draw: &Draw) {
    let old = chunk.translation();
    let placed = draw.state.placement;
    assert_eq!(draw.state.delta, old.span_delta(), "{label}");
    // The last step apart from the sign of a zero, the others to the bit.
    let new = ChunkTranslation::for_test(placed.origin, placed.snap, old.span_delta());
    assert_eq!(new, old, "{label}");
}

impl Receiver {
    fn clip(&self, clip: ArtifactSurfaceResolvedClip) -> ClipArea {
        let scissor = match clip {
            ArtifactSurfaceResolvedClip::Unclipped => return ClipArea::Unclipped,
            ArtifactSurfaceResolvedClip::Empty => return ClipArea::Empty,
            ArtifactSurfaceResolvedClip::Scissor(scissor) => scissor,
        };
        let [width, height] = self.size;
        let physical = resolve_graphics_pass_scissor_to_target_physical(
            self.scale,
            Some(scissor),
            None,
            (0, 0),
            (width, height),
        );
        physical.map_or(ClipArea::Empty, ClipArea::Scissor)
    }

    fn push_mask(&mut self, chunk: &PreparedArtifactSurfaceRasterChunk) {
        let [x, y, width, height] = chunk.localized_bounds_bits().map(f32::from_bits);
        let shape = if self.is_root {
            let rect = Rect {
                x,
                y,
                width,
                height,
            };
            exact_logical_scissor_for_rect(rect).map(GraphicsPassScissor::Logical)
        } else {
            let start = [x, y].map(|at| (at * self.scale).floor().max(0.0) as u32);
            let end = [x + width, y + height].map(|at| (at * self.scale).ceil().max(0.0) as u32);
            let size =
                [0, 1].map(|axis| end[axis].min(self.size[axis]).saturating_sub(start[axis]));
            (size[0] > 0 && size[1] > 0).then_some(GraphicsPassScissor::TargetPhysical([
                start[0], start[1], size[0], size[1],
            ]))
        };
        let shape = shape.map_or(ArtifactSurfaceResolvedClip::Empty, |shape| {
            ArtifactSurfaceResolvedClip::Scissor(shape)
        });
        let around = self.masks.last().copied().unwrap_or(ClipArea::Unclipped);
        self.masks.push(match self.clip(shape) {
            ClipArea::Scissor(shape) => around.intersect(shape),
            _ => ClipArea::Empty,
        });
    }

    /// The scissor of something with a clip of its own, or of the masks
    /// around it.
    fn scissor(&self, own: ClipArea) -> Option<[u32; 4]> {
        let masked = self.masks.last().copied().unwrap_or(ClipArea::Unclipped);
        match (own, masked) {
            (ClipArea::Scissor(scissor), _) | (_, ClipArea::Scissor(scissor)) => Some(scissor),
            _ => None,
        }
    }

    /// Whether `bounds`, with a pixel to spare, miss `clip` or are masked
    /// away.
    fn misses(&self, [x, y, width, height]: [f32; 4], clip: ClipArea) -> bool {
        if clip == ClipArea::Empty || self.masks.contains(&ClipArea::Empty) {
            return true;
        }
        let [left, top, w, h] = self
            .scissor(clip)
            .unwrap_or([0, 0, self.size[0], self.size[1]])
            .map(|at| at as f32);
        let [x, y, right, bottom] = [x, y, x + width, y + height].map(|at| at * self.scale);
        x - 1.0 >= left + w || y - 1.0 >= top + h || right + 1.0 <= left || bottom + 1.0 <= top
    }
}
