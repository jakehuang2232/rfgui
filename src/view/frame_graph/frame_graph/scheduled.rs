//! Compiles and executes a graph with the scheduler in
//! [`schedule`](crate::view::frame_graph::schedule).
//!
//! 1. [`lists`] removes commands that cannot be drawn. Every pass runs
//!    `setup`, and [`translate`] describes passes and lists to the scheduler.
//! 2. [`cache`] lowers the schedule into the parts of a [`CompiledGraph`]
//!    that the pass contexts read. It also keeps what the last frame computed
//!    in this step and the one before.
//! 3. [`allocate`] checks and creates everything the passes use.
//! 4. The passes and the commands prepare.
//!
//! Execution then follows the schedule's own steps and attachment operations.
//! When a generator fails, only what shows its output is missing.

mod allocate;
mod cache;
pub(crate) mod lists;
mod translate;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use super::*;
use crate::view::base_component::transient_target_texture_descriptors;
use crate::view::frame_graph::render_command::{PreparedRun, report_left_out};
use crate::view::frame_graph::schedule::Schedule;
use crate::view::frame_graph::schedule::attachment_ops::{ColorOps, RenderPassOps};
use crate::view::frame_graph::schedule::attachments::PassAttachments;
use crate::view::frame_graph::schedule::cut::LogicalPass;
use crate::view::frame_graph::schedule::error::ScheduleError;
use crate::view::frame_graph::schedule::input::{ResourceId, Unit, WorkId};
use crate::view::frame_graph::schedule::order::ExecuteStep;
use crate::view::frame_graph::schedule::values::ClearValues;
use crate::view::render_pass::render_target::{DrawTarget, render_target_bundle};
use crate::view::viewport::allocation_errors::CreationError;
pub(crate) use allocate::{AllocationFailure, AllocationFailureReason};
pub(crate) use cache::ScheduledCache;

/// Stands for a command list where passes are named.
pub(super) const LIST_PASS_NAME: &str = "CommandList";

/// A graph that is ready to execute. It has to stay until the frame is
/// submitted: it owns what the recorded draws read, and destroys it when
/// dropped.
pub(crate) struct ScheduledGraph {
    pub(crate) schedule: Schedule,
    /// By the scheduled pass that draws them.
    list_passes: FxHashMap<usize, PreparedListPass>,
    /// What the pass contexts look resources up in. It names no passes: the
    /// schedule has them.
    compiled: Rc<CompiledGraph>,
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
        let mut cache = std::mem::take(viewport.scheduled_cache());
        let result = self.compile_scheduled_with(&mut cache, viewport);
        *viewport.scheduled_cache() = cache;
        result
    }

    fn compile_scheduled_with(
        &mut self,
        cache: &mut ScheduledCache,
        viewport: &mut Viewport,
    ) -> Result<ScheduledGraph, ScheduledCompileError> {
        self.settle_command_lists(viewport);
        self.set_up_passes()?;
        viewport.touch_persistent_render_targets(self.declared_persistent_texture_keys());
        let (schedule, compiled) = self.schedule_available(cache, viewport)?;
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

    /// Schedules what the device has the resources for, and creates them.
    /// Every round leaves out more commands, so there is a last one.
    fn schedule_available(
        &mut self,
        cache: &mut ScheduledCache,
        viewport: &mut Viewport,
    ) -> Result<(Schedule, Rc<CompiledGraph>), ScheduledCompileError> {
        let mut made_room = false;
        let mut is_complete = true;
        loop {
            let schedule = self.schedule_drawable(cache, viewport)?;
            let mut order = Vec::with_capacity(schedule.plan.order.len());
            for &pass in &schedule.plan.order {
                if matches!(schedule.plan.passes[pass].unit, Unit::Work(_)) {
                    order.push(self.graph_pass(&schedule, pass)?);
                }
            }
            for &index in &order {
                validate_pass_descriptor(&self.passes[index].descriptor, &self.textures)?;
            }
            self.order = order;
            let compiled = cache.allocate(self, &schedule);
            // Prepare already looks targets up, which would create them
            // unchecked.
            let Err(failures) = self.create_resources(viewport, &schedule, &compiled) else {
                if is_complete {
                    viewport.creations_succeeded();
                }
                return Ok((schedule, compiled));
            };
            let is_out_of_memory = failures.iter().any(|failure| {
                failure.reason == AllocationFailureReason::Creation(CreationError::OutOfMemory)
            });
            if is_out_of_memory && !std::mem::replace(&mut made_room, true) {
                viewport.release_unused_render_targets();
                continue;
            }
            is_complete = false;
            if !self.leave_out_unavailable(&failures, &schedule, viewport) {
                return Err(ScheduledCompileError::Allocation(failures));
            }
        }
    }

    /// Schedules the passes and the commands that can be drawn.
    fn schedule_drawable(
        &mut self,
        cache: &mut ScheduledCache,
        viewport: &mut Viewport,
    ) -> Result<Schedule, ScheduledCompileError> {
        loop {
            match cache.schedules.schedule(&self.schedule_input()?) {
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
        for &pass in &schedule.plan.order {
            let LogicalPass {
                unit,
                entries,
                attachments,
                ..
            } = &schedule.plan.passes[pass];
            let Unit::Target(target) = unit else {
                let index = self.graph_pass(schedule, pass)?;
                self.passes[index].pass.prepare(ctx);
                continue;
            };
            let index = target.0 as usize;
            let Some(draw_target) = attachments
                .as_ref()
                .and_then(|attachments| self.draw_target(attachments, ctx))
            else {
                self.command_lists.incomplete.insert(index);
                continue;
            };
            let left_out = ctx.viewport.left_out_count();
            // The first entry is the clear.
            let entries = entries.iter().cloned().flatten();
            let positions = entries.filter_map(|entry| entry.checked_sub(1));
            let list = &self.command_lists.targets[index];
            let prepared = PreparedListPass {
                target: draw_target,
                runs: list.prepare(positions, &draw_target, ctx),
            };
            if ctx.viewport.left_out_count() != left_out {
                self.command_lists.incomplete.insert(index);
            }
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
        scheduled: &mut ScheduledGraph,
    ) -> Result<(), FrameGraphError> {
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let mut ctx = RecordContext::new(viewport, &textures, &buffers, &scheduled.compiled);
        let mut timings = PassTimingCollector::new(false);
        let mut lists = std::mem::take(&mut self.command_lists);
        let mut result = Ok(());
        let ScheduledGraph {
            schedule,
            list_passes,
            ..
        } = scheduled;
        let Schedule {
            plan, clear_values, ..
        } = &*schedule;
        // What generators were to write and did not.
        let mut missing = FxHashSet::default();
        for (step, clear_values) in plan.steps.iter().zip(clear_values) {
            let left_out = ctx.viewport.left_out_count();
            let passes = step_passes(step).iter().map(|&pass| &plan.passes[pass]);
            let reads_missing = !missing.is_empty()
                && passes.clone().any(|pass| {
                    matches!(pass.unit, Unit::Work(_))
                        && pass.uses.iter().any(|it| missing.contains(&it.resource))
                });
            result = if reads_missing {
                Err(FrameGraphError::Execution(
                    "a pass reads what a failed one was to write".into(),
                ))
            } else {
                self.execute_scheduled_step(
                    schedule,
                    list_passes,
                    &lists.targets,
                    step,
                    clear_values,
                    &mut ctx,
                    &mut timings,
                )
            };
            let is_incomplete = match &result {
                Ok(()) => ctx.viewport.left_out_count() != left_out,
                Err(FrameGraphError::Execution(_)) => true,
                Err(_) => false,
            };
            if is_incomplete && passes.clone().all(|pass| lists.is_generator(pass.unit)) {
                if let Err(FrameGraphError::Execution(reason)) = &result {
                    ctx.viewport
                        .report_skipped_render_pass(format!("a generator failed: {reason}"));
                    ctx.viewport.note_missing_work();
                }
                ctx.execution_failed = false;
                let uses = passes.flat_map(|pass| &pass.uses);
                for it in uses.filter(|it| it.writes) {
                    missing.insert(it.resource);
                    if let Some(key) = self.stable_key(it.resource) {
                        ctx.viewport.note_output_missing(key);
                    }
                }
                lists.leave_out_prepared(plan, list_passes, &missing, ctx.viewport);
                result = Ok(());
            }
            #[cfg(test)]
            {
                result = result.and_then(|()| execution_failure_test_support::after_step());
            }
            if result.is_err() {
                break;
            }
            if ctx.viewport.left_out_count() != left_out
                && let ExecuteStep::Render(group) = step
            {
                let units = group.passes.iter().map(|&pass| plan.passes[pass].unit);
                lists.incomplete.extend(units.filter_map(|unit| match unit {
                    Unit::Target(target) => Some(target.0 as usize),
                    Unit::Work(_) => None,
                }));
            }
        }
        if result.is_err() {
            abandon_execution(ctx.viewport, &scheduled.compiled);
        }
        self.command_lists = lists;
        self.textures = textures;
        self.buffers = buffers;
        if result.is_ok() {
            self.note_reused_gpu_paint_sources(viewport, schedule);
            let order = schedule.plan.order.iter();
            let units = order.map(|&pass| schedule.plan.passes[pass].unit);
            let textures = self.command_lists.incomplete_textures(units);
            let keys: Vec<_> = textures
                .into_iter()
                .filter_map(|TextureHandle(id)| self.stable_key(ResourceId::Declared(id)))
                .collect();
            let is_complete = self.command_lists.incomplete.is_empty();
            viewport.distrust_scene_targets(keys, is_complete);
        }
        result
    }

    /// Reused sources have no pass that could note it.
    fn note_reused_gpu_paint_sources(&self, viewport: &mut Viewport, schedule: &Schedule) {
        if self.command_lists.reusable_gpu_paint_sources.is_empty() {
            return;
        }
        let spans = schedule.plan.resource_spans.iter();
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
        let unit = schedule.plan.passes[pass].unit;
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

    fn execute_scheduled_step(
        &mut self,
        schedule: &Schedule,
        list_passes: &FxHashMap<usize, PreparedListPass>,
        lists: &[CommandList],
        step: &ExecuteStep,
        clear_values: &ClearValues,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(), FrameGraphError> {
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
            passes.push(match schedule.plan.passes[pass].unit {
                Unit::Work(_) => RecordedPass::Graph(self.graph_pass(schedule, pass)?),
                Unit::Target(target) => {
                    // Without anything prepared there is nothing to draw.
                    let Some(prepared) = list_passes.get(&pass) else {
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
            .and_then(|pass| schedule.mismatches.get(pass))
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
            graph.record_scheduled_group(&passes, &group.ops, clear_values, ctx, encoder, timings);
        })
    }

    fn record_scheduled_group(
        &mut self,
        passes: &[RecordedPass<'_>],
        ops: &RenderPassOps,
        clear_values: &ClearValues,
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
            .enumerate()
            .map(|(position, (color, (view, resolve_target)))| {
                let load_op = color.load_op.map(|()| clear_values.color(position));
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: resolve_target.as_ref(),
                    ops: wgpu_operations(load_op, color.store_op, |[r, g, b, a]| wgpu::Color {
                        r,
                        g,
                        b,
                        a,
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
                    depth_ops: depth_stencil.depth.map(|depth| {
                        wgpu_operations(depth.load_op, depth.store_op, |()| clear_values.depth)
                    }),
                    stencil_ops: depth_stencil.stencil.map(|stencil| {
                        wgpu_operations(stencil.load_op, stencil.store_op, |()| {
                            clear_values.stencil
                        })
                    }),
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

    /// The key of a texture that outlives the frame.
    fn stable_key(&self, resource: ResourceId) -> Option<PersistentTextureKey> {
        let ResourceId::Declared(id) = resource else {
            return None;
        };
        self.texture_metadata.get(id as usize)?.stable_key
    }

    /// The inverse of `resource_handle`: textures first, then buffers.
    fn resource_id(&self, handle: ResourceHandle) -> ResourceId {
        ResourceId::Declared(match handle {
            ResourceHandle::Texture(TextureHandle(id)) => id,
            ResourceHandle::Buffer(BufferHandle(id)) => self.textures.len() as u32 + id,
        })
    }
}

fn step_passes(step: &ExecuteStep) -> &[usize] {
    match step {
        ExecuteStep::Compute { pass } | ExecuteStep::Transfer { pass } => {
            std::slice::from_ref(pass)
        }
        ExecuteStep::Render(group) => &group.passes,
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
