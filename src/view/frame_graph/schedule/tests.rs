use std::rc::Rc;

use super::Schedule;
use super::command::*;
use super::cut::LogicalPass;
use super::error::{AttachmentMismatch, ScheduleError};
use super::input::*;
use super::order::ExecuteStep;
use super::schedule;
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, AttachmentStoreOp, ColorAlphaEffect, CopyConversion,
    GraphicsColorAttachmentOps, PassKind, ResourceLifetime, ResourceUsage, SurfaceDesc,
    TextureAspectState,
};
use crate::view::frame_graph::{BufferDesc, TextureDesc};

mod attachment_tests;
mod cache_tests;
mod cut_tests;
mod input_tests;
mod order_tests;
mod random_scenes;
mod rewrite_tests;

const ROOT: TargetId = TargetId(0);
const CHILD: TargetId = TargetId(1);
const FREE: Permits = Permits::MERGE.union(Permits::ORDER_BY_RESOURCES);
const READ: Option<TextureAspectState> = Some(TextureAspectState::Read);
const WRITE: Option<TextureAspectState> = Some(TextureAspectState::Write);

fn color_desc() -> TextureDesc {
    TextureDesc::new(
        64,
        64,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureDimension::D2,
    )
}

fn depth_stencil_desc() -> TextureDesc {
    TextureDesc::new(
        64,
        64,
        wgpu::TextureFormat::Depth24PlusStencil8,
        wgpu::TextureDimension::D2,
    )
}

/// An input under construction, with a surface the size of `color_desc`.
struct Scene {
    input: ScheduleInput,
}

impl Scene {
    fn new() -> Self {
        Self {
            input: ScheduleInput {
                surface: Some(SurfaceDesc {
                    width: 64,
                    height: 64,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    sample_count: 1,
                    depth_stencil_format: Some(wgpu::TextureFormat::Depth24PlusStencil8),
                }),
                ..ScheduleInput::default()
            },
        }
    }

    fn resource(&mut self, desc: ResourceDesc, lifetime: ResourceLifetime) -> ResourceId {
        let id = self.input.resources.len() as u32;
        self.input.resources.push(ResourceDecl {
            id,
            desc,
            lifetime,
            stable_key: None,
        });
        ResourceId::Declared(id)
    }

    fn transient(&mut self, desc: TextureDesc) -> ResourceId {
        self.resource(ResourceDesc::Texture(desc), ResourceLifetime::Transient)
    }

    fn persistent(&mut self, desc: TextureDesc) -> ResourceId {
        self.resource(ResourceDesc::Texture(desc), ResourceLifetime::Persistent)
    }

    /// A buffer that already has contents.
    fn buffer(&mut self) -> ResourceId {
        let desc = BufferDesc {
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            label: None,
        };
        self.resource(ResourceDesc::Buffer(desc), ResourceLifetime::Persistent)
    }

    fn target(
        &mut self,
        id: TargetId,
        color: ResourceId,
        depth_stencil: Option<ResourceId>,
        entries: Vec<ListEntry>,
    ) {
        self.input.targets.push(TargetList {
            id,
            color,
            depth_stencil,
            entries: entries.into(),
        });
    }

    fn sequence(&mut self, items: Vec<SequenceItem>) {
        self.input.sequence = items;
    }

    fn change_entries(&mut self, target: usize, change: impl FnOnce(&mut Vec<ListEntry>)) {
        let entries = &mut self.input.targets[target].entries;
        let mut changed = entries.to_vec();
        change(&mut changed);
        *entries = changed.into();
    }

    fn schedule(&self) -> Schedule {
        schedule(&self.input).expect("the input is valid")
    }
}

fn work(id: u64, kind: PassKind, target: CommandTarget, permits: Permits) -> Work {
    let resources = CommandResources {
        reads: Vec::new(),
        writes: Vec::new(),
        target,
    };
    Work {
        id: WorkId(id),
        kind,
        desc: RenderCommandDesc {
            permits,
            ..RenderCommandDesc::new(resources)
        },
        request_pending: false,
        alpha_effect: ColorAlphaEffect::PreservesOpaque,
        full_target_copy: None,
    }
}

impl Work {
    fn reads(mut self, resource: ResourceId, usage: ResourceUsage) -> Self {
        self.desc
            .resources
            .reads
            .push(ResourceRead { resource, usage });
        self
    }

    fn writes(mut self, resource: ResourceId, access: WriteAccess) -> Self {
        self.desc
            .resources
            .writes
            .push(ResourceWrite { resource, access });
        self
    }

    fn with_permits(mut self, permits: Permits) -> Self {
        self.desc.permits = permits;
        self
    }

    fn requested(mut self) -> Self {
        self.desc.side_effects = SideEffects::EXTERNAL_OUTPUT;
        self.request_pending = true;
        self
    }
}

/// A list command that shares passes freely.
fn draw(id: u64, depth: Option<TextureAspectState>, stencil: Option<TextureAspectState>) -> Work {
    let target = CommandTarget::Inherited { depth, stencil };
    work(id, PassKind::Graphics, target, FREE)
}

fn compute(id: u64) -> Work {
    work(id, PassKind::Compute, CommandTarget::Own, FREE)
}

/// A pass of its own drawing into `color`.
fn color_pass(id: u64, color: ResourceId, ops: GraphicsColorAttachmentOps) -> Work {
    let target = if color == ResourceId::SurfaceColor {
        CommandTarget::Surface
    } else {
        CommandTarget::Own
    };
    work(id, PassKind::Graphics, target, FREE).writes(color, WriteAccess::Color(ops))
}

fn load() -> GraphicsColorAttachmentOps {
    GraphicsColorAttachmentOps::load()
}

fn clear() -> GraphicsColorAttachmentOps {
    GraphicsColorAttachmentOps::clear([0.0, 0.0, 0.0, 1.0])
}

/// Copies all of `source` to the surface.
fn present(id: u64, source: ResourceId) -> Work {
    Work {
        full_target_copy: Some(TargetCopy {
            source,
            conversion: CopyConversion::Identity,
        }),
        ..color_pass(id, ResourceId::SurfaceColor, clear())
            .reads(source, ResourceUsage::SampledRead)
    }
}

/// The pass made of the work with this id alone.
fn pass_of(schedule: &Schedule, id: u64) -> usize {
    schedule
        .plan
        .passes
        .iter()
        .position(|pass| pass.unit == Unit::Work(WorkId(id)))
        .expect("the work has a pass")
}

/// The list entries each of the target's passes draws.
fn split(schedule: &Schedule, target: TargetId) -> Vec<Vec<usize>> {
    schedule
        .plan
        .passes
        .iter()
        .filter(|pass| pass.unit == Unit::Target(target))
        .map(|pass| pass.entries.iter().cloned().flatten().collect())
        .collect()
}

/// The logical passes in each execution step.
fn steps(schedule: &Schedule) -> Vec<Vec<usize>> {
    schedule
        .plan
        .steps
        .iter()
        .map(|step| match step {
            ExecuteStep::Render(group) => group.passes.clone(),
            ExecuteStep::Compute { pass } | ExecuteStep::Transfer { pass } => vec![*pass],
        })
        .collect()
}

/// The versions the pass reads and writes.
fn versions(pass: &LogicalPass, resource: ResourceId) -> (Option<u32>, Option<u32>) {
    let resource_use = pass.resource_use(resource).expect("the pass uses it");
    (resource_use.read_version, resource_use.write_version)
}
