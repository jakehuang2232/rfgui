//! Compiles and executes a graph with the scheduler in
//! [`schedule`](crate::view::frame_graph::schedule).
//!
//! 1. [`lists`] removes commands that cannot be drawn. Every pass runs
//!    `setup`, and [`translate`] describes passes and lists to the scheduler.
//! 2. The schedule is lowered into the parts of a [`CompiledGraph`] that the
//!    pass contexts read.
//! 3. [`allocate`] checks and creates everything the passes use.
//! 4. The passes and the commands prepare.
//!
//! Execution then follows the schedule's own steps and attachment operations.

mod allocate;
pub(crate) mod lists;
mod translate;

#[cfg(test)]
mod tests;

use super::*;
use crate::view::base_component::transient_target_texture_descriptors;
use crate::view::frame_graph::render_command::{PreparedRun, report_left_out};
use crate::view::frame_graph::schedule::attachment_ops::{ColorOps, RenderPassOps};
use crate::view::frame_graph::schedule::attachments::PassAttachments;
use crate::view::frame_graph::schedule::cut::LogicalPass;
use crate::view::frame_graph::schedule::error::ScheduleError;
use crate::view::frame_graph::schedule::input::{ResourceId, Unit, WorkId};
use crate::view::frame_graph::schedule::order::ExecuteStep;
use crate::view::frame_graph::schedule::{Schedule, schedule};
use crate::view::render_pass::render_target::{DrawTarget, render_target_bundle};
pub(crate) use allocate::AllocationFailure;

/// Stands for a command list where passes are named.
pub(super) const LIST_PASS_NAME: &str = "CommandList";

/// A graph that is ready to execute.
pub(crate) struct ScheduledGraph {
    pub(crate) schedule: Schedule,
    /// By the scheduled pass that draws them.
    list_passes: FxHashMap<usize, PreparedListPass>,
    /// What the pass contexts look resources up in. Its passes and its
    /// execution plan are empty: the schedule has both.
    compiled: CompiledGraph,
}

/// The commands of a list that one scheduled pass draws.
pub(super) struct PreparedListPass {
    pub(super) target: DrawTarget,
    pub(super) runs: Vec<PreparedRun>,
}

/// Why a graph did not compile. No pass has prepared or recorded anything,
/// unless the uploads after `prepare` are what failed.
#[derive(Debug)]
pub(crate) enum ScheduledCompileError {
    Graph(FrameGraphError),
    Schedule(ScheduleError),
    /// Resources the device cannot provide.
    Allocation(Vec<AllocationFailure>),
}

impl From<FrameGraphError> for ScheduledCompileError {
    fn from(error: FrameGraphError) -> Self {
        Self::Graph(error)
    }
}

impl From<ScheduleError> for ScheduledCompileError {
    fn from(error: ScheduleError) -> Self {
        Self::Schedule(error)
    }
}

impl FrameGraph {
    pub(crate) fn compile_scheduled(
        &mut self,
        viewport: &mut Viewport,
    ) -> Result<ScheduledGraph, ScheduledCompileError> {
        let schedule = self.schedule_drawable(viewport)?;
        let mut order = Vec::with_capacity(schedule.order.len());
        for &pass in &schedule.order {
            if matches!(schedule.passes[pass].unit, Unit::Work(_)) {
                order.push(self.graph_pass(&schedule, pass)?);
            }
        }
        for &index in &order {
            validate_pass_descriptor(&self.passes[index].descriptor, &self.textures)?;
        }
        let compiled = self.lower(&schedule);
        // Prepare already looks targets up, which would create them unchecked.
        self.create_resources(viewport, &schedule, &compiled)
            .map_err(ScheduledCompileError::Allocation)?;

        self.order = order;
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let mut ctx = PrepareContext::new(viewport, &textures, &buffers, &compiled);
        let list_passes = self.prepare_scheduled(&schedule, &mut ctx);
        let uploads = flush_frame_uploads(ctx.viewport);
        self.textures = textures;
        self.buffers = buffers;
        uploads?;
        Ok(ScheduledGraph {
            schedule,
            list_passes: list_passes?,
            compiled,
        })
    }

    /// Schedules the passes and the commands that can be drawn.
    fn schedule_drawable(
        &mut self,
        viewport: &mut Viewport,
    ) -> Result<Schedule, ScheduledCompileError> {
        self.settle_command_lists(viewport);
        self.set_up_passes()?;
        viewport.touch_persistent_render_targets(self.declared_persistent_texture_keys());
        loop {
            match schedule(&self.schedule_input()?) {
                Ok(schedule) => return Ok(schedule),
                Err(error) if self.leave_out_unschedulable(&error, viewport) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Prepares everything that runs, in the order it runs.
    fn prepare_scheduled(
        &mut self,
        schedule: &Schedule,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Result<FxHashMap<usize, PreparedListPass>, FrameGraphError> {
        let mut list_passes = FxHashMap::default();
        for &pass in &schedule.order {
            let LogicalPass {
                unit,
                entries,
                attachments,
                ..
            } = &schedule.passes[pass];
            let Unit::Target(target) = unit else {
                let index = self.graph_pass(schedule, pass)?;
                self.passes[index].pass.prepare(ctx);
                continue;
            };
            let Some(draw_target) = attachments
                .as_ref()
                .filter(|attachments| attachments.mismatch.is_none())
                .and_then(|attachments| self.draw_target(attachments, ctx))
            else {
                continue;
            };
            // The first entry is the clear.
            let positions = entries.iter().filter_map(|entry| entry.checked_sub(1));
            let list = &self.command_lists.targets[target.0 as usize];
            let prepared = PreparedListPass {
                target: draw_target,
                runs: list.prepare(positions, &draw_target, ctx),
            };
            list_passes.insert(pass, prepared);
        }
        Ok(list_passes)
    }

    /// Describes what the attachments really are: the surface, where the
    /// schedule draws straight into it.
    fn draw_target(
        &self,
        attachments: &PassAttachments,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Option<DrawTarget> {
        let depth_stencil = attachments.depth_stencil.is_some();
        match attachments.colors.first()?.resource {
            ResourceId::SurfaceColor => {
                let surface = self.surface_desc.as_ref()?;
                Some(DrawTarget::of_surface(surface, depth_stencil, ctx.viewport))
            }
            ResourceId::SurfaceDepthStencil => None,
            ResourceId::Declared(id) => {
                DrawTarget::of_texture(TextureHandle(id), depth_stencil, ctx)
            }
        }
    }

    /// Records every step of a schedule this graph compiled to.
    pub(crate) fn execute_scheduled(
        &mut self,
        viewport: &mut Viewport,
        scheduled: &ScheduledGraph,
    ) -> Result<(), FrameGraphError> {
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let mut ctx = RecordContext::new(viewport, &textures, &buffers, &scheduled.compiled);
        let mut timings = PassTimingCollector::new(false);
        let lists = std::mem::take(&mut self.command_lists);
        let mut result = Ok(());
        for step in &scheduled.schedule.steps {
            result = self.execute_scheduled_step(
                scheduled,
                &lists.targets,
                step,
                &mut ctx,
                &mut timings,
            );
            #[cfg(test)]
            {
                result = result.and_then(|()| execution_failure_test_support::after_step());
            }
            if result.is_err() {
                break;
            }
        }
        if result.is_err() {
            abandon_execution(ctx.viewport, &scheduled.compiled);
        }
        self.command_lists = lists;
        self.textures = textures;
        self.buffers = buffers;
        if result.is_ok() {
            self.note_reused_gpu_paint_sources(viewport, &scheduled.schedule);
        }
        result
    }

    /// Reused sources have no pass that could note it.
    fn note_reused_gpu_paint_sources(&self, viewport: &mut Viewport, schedule: &Schedule) {
        if self.command_lists.reusable_gpu_paint_sources.is_empty() {
            return;
        }
        let spans = schedule.resource_spans.iter();
        let read: FxHashSet<_> = spans.map(|span| span.resource).collect();
        for (&id, &texture) in &self.gpu_paint_sources {
            let resource = self.resource_id(ResourceHandle::Texture(texture));
            if self.reuses_gpu_paint_source(id) && read.contains(&resource) {
                viewport.note_gpu_paint_source_reused(id);
            }
        }
    }

    /// The pass added to this graph that a scheduled pass stands for.
    fn graph_pass(&self, schedule: &Schedule, pass: usize) -> Result<usize, FrameGraphError> {
        let unit = schedule.passes[pass].unit;
        match unit {
            Unit::Work(WorkId(id)) => usize::try_from(id)
                .ok()
                .filter(|&index| index < self.passes.len()),
            // Drawing a target's list has no pass object to run.
            Unit::Target(_) => None,
        }
        .ok_or_else(|| FrameGraphError::Execution(format!("no pass was added for {unit:?}")))
    }

    fn scheduled_pass_name(&self, schedule: &Schedule, pass: usize) -> &'static str {
        self.graph_pass(schedule, pass)
            .map_or(LIST_PASS_NAME, |index| self.passes[index].descriptor.name)
    }

    /// Plans allocations for the resources the schedule's passes use. Uses
    /// are counted in steps, not passes, because everything in one render
    /// pass is in use at once. Who writes and reads a resource stays with the
    /// schedule.
    fn lower(&self, schedule: &Schedule) -> CompiledGraph {
        let mut texture_bindings = TextureBindings::default();
        if let Ok(forwarding) = &schedule.rewrite {
            let depth_stencil = forwarding
                .depth_stencil
                .map(|resource| (resource, ExternalTextureBinding::SurfaceDepthStencil));
            let color = (forwarding.color, ExternalTextureBinding::SurfaceColor);
            for (resource, binding) in std::iter::once(color).chain(depth_stencil) {
                if let Some(ResourceHandle::Texture(handle)) = self.resource_handle(resource) {
                    texture_bindings.insert(handle, binding);
                }
            }
        }
        let mut resources: Vec<_> = schedule
            .resource_spans
            .iter()
            .filter_map(|span| {
                let handle = self.resource_handle(span.resource)?;
                let metadata = self.resource_metadata(handle);
                Some(CompiledResource {
                    handle,
                    stable_key: metadata.stable_key,
                    kind: metadata.kind,
                    allocation_class: metadata.allocation_class,
                    lifetime: metadata.lifetime,
                    first_use_pass_index: span.first_step,
                    last_use_pass_index: span.last_step,
                    producer_passes: Vec::new(),
                    consumer_passes: Vec::new(),
                    allocation_id: None,
                    allocation_owner: AllocationOwner::AllocatorManaged,
                    external_binding: None,
                })
            })
            .collect();
        resources.sort_by_key(|resource| resource_sort_key(resource.handle));
        let (resources, allocation_plan, texture_allocation_ids, buffer_bindings) = self
            .allocate_compiled_resources(
                resources,
                &[],
                &[],
                &texture_bindings,
                TextureSharing::SameExtent,
            );
        let texture_stable_keys = resources
            .iter()
            .filter_map(|resource| match resource.handle {
                ResourceHandle::Texture(handle) => Some((handle, resource.stable_key?)),
                ResourceHandle::Buffer(_) => None,
            })
            .collect();
        CompiledGraph {
            resources,
            allocation_plan,
            culled_passes: schedule
                .culled
                .iter()
                .filter_map(|&pass| self.graph_pass(schedule, pass).ok())
                .collect(),
            texture_allocation_ids,
            buffer_bindings,
            texture_stable_keys,
            texture_bindings,
            ..CompiledGraph::default()
        }
    }

    fn execute_scheduled_step(
        &mut self,
        scheduled: &ScheduledGraph,
        lists: &[CommandList],
        step: &ExecuteStep,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
        let schedule = &scheduled.schedule;
        let group = match step {
            ExecuteStep::Compute { pass } => {
                let index = self.graph_pass(schedule, *pass)?;
                return self.execute_compute_pass(index, ctx, timings);
            }
            ExecuteStep::Transfer { pass } => {
                let index = self.graph_pass(schedule, *pass)?;
                return self.execute_transfer_pass(index, ctx, timings);
            }
            ExecuteStep::Render(group) => group,
        };
        let names = |graph: &Self| {
            let passes = group.passes.iter();
            let names: Vec<_> = passes
                .map(|&pass| graph.scheduled_pass_name(schedule, pass))
                .collect();
            names.join(", ")
        };
        let mut passes = Vec::with_capacity(group.passes.len());
        for &pass in &group.passes {
            passes.push(match schedule.passes[pass].unit {
                Unit::Work(_) => RecordedPass::Graph(self.graph_pass(schedule, pass)?),
                Unit::Target(target) => {
                    // Without anything prepared there is nothing to draw.
                    let Some(prepared) = scheduled.list_passes.get(&pass) else {
                        continue;
                    };
                    RecordedPass::List(&lists[target.0 as usize], prepared)
                }
            });
        }
        // Passes sharing a render pass have the same attachments.
        if let Some(mismatch) = group
            .passes
            .first()
            .and_then(|&pass| schedule.passes[pass].attachments.as_ref()?.mismatch)
        {
            let reason = format!("its attachments do not fit together: {mismatch:?}");
            report_skipped_passes(ctx, &names(self), &reason);
            return Ok(());
        }
        let draws_surface = group
            .ops
            .colors
            .iter()
            .any(|color| color.resource == ResourceId::SurfaceColor);
        if draws_surface && !ctx.viewport.acquire_frame_surface() {
            return Err(FrameGraphError::SurfaceUnavailable);
        }
        self.record_graphics_group(names, ctx, |graph, ctx, encoder| {
            graph.record_scheduled_group(&passes, &group.ops, ctx, encoder, timings);
        })
    }

    fn record_scheduled_group(
        &mut self,
        passes: &[RecordedPass<'_>],
        ops: &RenderPassOps,
        ctx: &mut RecordContext<'_, '_>,
        encoder: &mut wgpu::CommandEncoder,
        timings: &mut PassTimingCollector,
    ) {
        let color_views: Option<Vec<_>> = ops
            .colors
            .iter()
            .map(|color| color_attachment_views(ctx, color))
            .collect();
        let depth_stencil_view = ops
            .depth_stencil
            .map(|depth_stencil| depth_stencil_attachment_view(ctx, depth_stencil.resource));
        let (Some(color_views), false) = (color_views, matches!(depth_stencil_view, Some(None)))
        else {
            ctx.execution_failed = true;
            return;
        };

        let color_attachments: Vec<_> = ops
            .colors
            .iter()
            .zip(&color_views)
            .map(|(color, (view, resolve_target))| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: resolve_target.as_ref(),
                    ops: wgpu_operations(color.load_op, color.store_op, |[r, g, b, a]| {
                        wgpu::Color { r, g, b, a }
                    }),
                    depth_slice: None,
                })
            })
            .collect();
        let depth_stencil_attachment = ops
            .depth_stencil
            .zip(depth_stencil_view.as_ref().and_then(Option::as_ref))
            .map(
                |(depth_stencil, view)| wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: depth_stencil
                        .depth
                        .map(|depth| wgpu_operations(depth.load_op, depth.store_op, |v| v)),
                    stencil_ops: depth_stencil
                        .stencil
                        .map(|stencil| wgpu_operations(stencil.load_op, stencil.store_op, |v| v)),
                },
            );
        self.record_render_pass(
            passes.iter().copied(),
            &color_attachments,
            depth_stencil_attachment,
            ctx,
            encoder,
            timings,
        );
    }

    /// The handle behind a scheduler resource; the surface has none.
    fn resource_handle(&self, resource: ResourceId) -> Option<ResourceHandle> {
        let ResourceId::Declared(id) = resource else {
            return None;
        };
        let texture_count = self.textures.len() as u32;
        Some(match id.checked_sub(texture_count) {
            None => ResourceHandle::Texture(TextureHandle(id)),
            Some(buffer) => ResourceHandle::Buffer(BufferHandle(buffer)),
        })
    }

    /// The inverse of `resource_handle`: textures first, then buffers.
    fn resource_id(&self, handle: ResourceHandle) -> ResourceId {
        ResourceId::Declared(match handle {
            ResourceHandle::Texture(TextureHandle(id)) => id,
            ResourceHandle::Buffer(BufferHandle(id)) => self.textures.len() as u32 + id,
        })
    }
}

/// The view to draw into, and the one its samples resolve to.
fn color_attachment_views(
    ctx: &mut RecordContext<'_, '_>,
    color: &ColorOps,
) -> Option<(wgpu::TextureView, Option<wgpu::TextureView>)> {
    match color.resource {
        ResourceId::SurfaceColor => {
            let parts = ctx.viewport.frame_parts()?;
            // The surface itself, where the frame also has a multisampled
            // texture for it.
            Some((parts.resolve_view.or(parts.view)?.clone(), None))
        }
        ResourceId::SurfaceDepthStencil => None,
        ResourceId::Declared(id) => {
            let bundle = render_target_bundle(ctx, TextureHandle(id))?;
            Some(match bundle.msaa_view {
                Some(samples) => (samples, color.resolve.then_some(bundle.view)),
                None => (bundle.view, None),
            })
        }
    }
}

fn depth_stencil_attachment_view(
    ctx: &mut RecordContext<'_, '_>,
    resource: ResourceId,
) -> Option<wgpu::TextureView> {
    match resource {
        ResourceId::SurfaceColor => None,
        ResourceId::SurfaceDepthStencil => ctx.viewport.frame_parts()?.depth_view.cloned(),
        ResourceId::Declared(id) => render_target_attachment_view(ctx, TextureHandle(id)),
    }
}

fn wgpu_operations<V, W>(
    load_op: AttachmentLoadOp<V>,
    store_op: AttachmentStoreOp,
    clear_value: impl FnOnce(V) -> W,
) -> wgpu::Operations<W> {
    wgpu::Operations {
        load: match load_op {
            AttachmentLoadOp::Load => wgpu::LoadOp::Load,
            AttachmentLoadOp::Clear(value) => wgpu::LoadOp::Clear(clear_value(value)),
        },
        store: to_wgpu_store_op(store_op),
    }
}
