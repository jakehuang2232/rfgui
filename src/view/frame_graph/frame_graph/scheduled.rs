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
//! A command or a pass that fails is missing from the frame, together with
//! what shows its output. Only without anything to present does the frame
//! itself fail.

mod adopt;
mod allocate;
mod cache;
pub(crate) mod lists;
mod texture_slots;
mod translate;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use super::*;
use crate::view::frame_graph::render_command::{PreparedRun, report_left_out};
use crate::view::frame_graph::schedule::Schedule;
use crate::view::frame_graph::schedule::attachment_ops::{ColorOps, RenderPassOps};
use crate::view::frame_graph::schedule::attachments::PassAttachments;
use crate::view::frame_graph::schedule::cut::LogicalPass;
use crate::view::frame_graph::schedule::error::ScheduleError;
use crate::view::frame_graph::schedule::input::{ResourceId, TargetId, Unit, WorkId};
use crate::view::frame_graph::schedule::order::ExecuteStep;
use crate::view::frame_graph::schedule::plan::FinalPlan;
use crate::view::frame_graph::schedule::values::ClearValues;
use crate::view::gpu_paint::GpuPaintSource;
use crate::view::render_pass::buffer_bindings::GraphicsBufferBindings;
use crate::view::render_pass::rect_batch::RectDrawBatch;
use crate::view::render_pass::render_target::{DrawTarget, render_target_bundle};
use crate::view::viewport::allocation_errors::CreationError;
#[cfg(test)]
use execution_failure_test_support::Stage;
use lists::CommandLists;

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
    /// The scheduled passes that failed to prepare.
    unprepared: FxHashSet<usize>,
    /// What the pass contexts look resources up in. It names no passes: the
    /// schedule has them.
    compiled: Rc<CompiledGraph>,
    pub(crate) profile: ScheduledProfile,
}

/// What the parts of compiling and executing took, for the render trace.
#[derive(Default)]
pub(crate) struct ScheduledProfile {
    pub(crate) setup_ms: f64,
    /// Scheduling, and creating what the schedule needs.
    pub(crate) schedule_ms: f64,
    pub(crate) prepare_ms: f64,
    /// By name, only when the viewport traces compile details.
    pub(crate) prepared: Vec<(String, f64, usize)>,
    pub(crate) execute: ExecuteProfile,
}

/// The commands of a list that one scheduled pass draws.
pub(super) struct PreparedListPass {
    pub(super) target: DrawTarget,
    pub(super) runs: Vec<PreparedRun>,
}

/// Why a graph did not compile. No pass has prepared or recorded anything,
/// unless the uploads after `prepare` are what failed.
#[derive(Debug)]
#[allow(dead_code, reason = "read by the warning that reports it")]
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
        let mut clock = PhaseClock::start();
        self.settle_command_lists(viewport);
        self.set_up_passes()?;
        let setup_ms = clock.lap_ms();
        viewport.touch_persistent_render_targets(self.declared_persistent_texture_keys());
        let (schedule, compiled) = self.schedule_available(cache, viewport)?;
        let schedule_ms = clock.lap_ms();
        let mut timings = PassTimingCollector::new(viewport.debug_options().trace_compile_detail);
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let mut ctx = PrepareContext::new(viewport, &textures, &buffers, &compiled);
        let prepared = self.prepare_scheduled(&schedule, &mut ctx, &mut timings);
        let uploads = flush_frame_uploads(ctx.viewport);
        self.textures = textures;
        self.buffers = buffers;
        uploads?;
        let (list_passes, unprepared) = prepared?;
        Ok(ScheduledGraph {
            schedule,
            list_passes,
            unprepared,
            compiled,
            profile: ScheduledProfile {
                setup_ms,
                schedule_ms,
                prepare_ms: clock.lap_ms(),
                prepared: timings.finish(),
                execute: ExecuteProfile::default(),
            },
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

    /// Prepares everything that runs, in the order it runs. Also returns the
    /// passes that failed to.
    fn prepare_scheduled(
        &mut self,
        schedule: &Schedule,
        ctx: &mut PrepareContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<(FxHashMap<usize, PreparedListPass>, FxHashSet<usize>), FrameGraphError> {
        let mut list_passes = FxHashMap::default();
        let mut unprepared = FxHashSet::default();
        for &pass in &schedule.plan.order {
            let LogicalPass {
                unit,
                entries,
                attachments,
                ..
            } = &schedule.plan.passes[pass];
            let started_at = timings.start();
            let Unit::Target(target) = unit else {
                let index = self.graph_pass(schedule, pass)?;
                let name = self.passes[index].pass.name();
                let result = catch_unwind(AssertUnwindSafe(|| {
                    #[cfg(test)]
                    execution_failure_test_support::enter(Stage::Prepare);
                    self.passes[index].pass.prepare(ctx);
                }));
                if let Err(payload) = result {
                    report_failed_pass(ctx.viewport, name, panic_message(&*payload));
                    unprepared.insert(pass);
                }
                timings.record(name, started_at);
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
            timings.record(LIST_PASS_NAME, started_at);
        }
        Ok((list_passes, unprepared))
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

    /// Records every step of a schedule this graph compiled to. What fails is
    /// left out, unless that leaves nothing to present.
    pub(crate) fn execute_scheduled(
        &mut self,
        viewport: &mut Viewport,
        scheduled: &mut ScheduledGraph,
    ) -> Result<(), FrameGraphError> {
        let drawn_by_passes = self.scheduled_gpu_paint_passes(&scheduled.schedule);
        for (source, ..) in &drawn_by_passes {
            viewport.begin_gpu_paint_source(source, None);
        }
        let textures = std::mem::take(&mut self.textures);
        let buffers = std::mem::take(&mut self.buffers);
        let compiled = Rc::clone(&scheduled.compiled);
        let mut ctx = RecordContext::new(viewport, &textures, &buffers, &compiled);
        let mut clock = PhaseClock::start();
        let mut timings = PassTimingCollector::new(ctx.viewport.debug_options().trace_render_time);
        let mut lists = std::mem::take(&mut self.command_lists);
        let result = self.execute_scheduled_steps(scheduled, &mut lists, &mut ctx, &mut timings);
        scheduled.profile.execute = ExecuteProfile {
            total_ms: clock.lap_ms(),
            pass_count: scheduled.schedule.plan.order.len(),
            ordered_passes: timings.finish(),
            detail_ordered: ctx.take_detail_timings(),
        };
        self.command_lists = lists;
        self.textures = textures;
        self.buffers = buffers;
        let missing = result?;
        for (source, is_kept, output) in drawn_by_passes {
            if !missing.contains(&output) {
                viewport.note_gpu_paint_source_written(source.id.get(), is_kept);
            }
        }

        let schedule = &scheduled.schedule;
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
        Ok(())
    }

    /// Returns what was to be written and is not.
    fn execute_scheduled_steps(
        &mut self,
        scheduled: &mut ScheduledGraph,
        lists: &mut CommandLists,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<FxHashSet<ResourceId>, FrameGraphError> {
        let ScheduledGraph {
            schedule,
            list_passes,
            unprepared,
            ..
        } = scheduled;
        let plan = &schedule.plan;
        // What passes were to write and nothing did.
        let mut missing = FxHashSet::default();
        for (step, clear_values) in plan.steps.iter().zip(&schedule.clear_values) {
            let is_blocked = |&pass: &usize| {
                let LogicalPass { unit, uses, .. } = &plan.passes[pass];
                // A list has left out what it cannot show by now.
                matches!(unit, Unit::Work(_))
                    && (unprepared.contains(&pass)
                        || uses
                            .iter()
                            .any(|it| it.reads && missing.contains(&it.resource)))
            };
            let (blocked, passes): (Vec<_>, Vec<_>) =
                step_passes(step).iter().copied().partition(is_blocked);
            let mut outcome = Outcome::default();
            if !passes.is_empty() {
                outcome = self.execute_scheduled_step(
                    schedule,
                    list_passes,
                    &lists.targets,
                    step,
                    &passes,
                    clear_values,
                    ctx,
                    timings,
                )?;
            }
            outcome.failed.extend(blocked);
            self.note_failures(plan, lists, list_passes, outcome, &mut missing, ctx);
            #[cfg(test)]
            execution_failure_test_support::after_step()?;
        }
        if missing.contains(&ResourceId::SurfaceColor) {
            return Err(FrameGraphError::Execution(
                "nothing was drawn to the surface".into(),
            ));
        }
        Ok(missing)
    }

    /// Leaves out what shows something that was not drawn.
    fn note_failures(
        &self,
        plan: &FinalPlan,
        lists: &mut CommandLists,
        list_passes: &mut FxHashMap<usize, PreparedListPass>,
        Outcome { failed, incomplete }: Outcome,
        missing: &mut FxHashSet<ResourceId>,
        ctx: &mut RecordContext<'_, '_>,
    ) {
        for &pass in failed.iter().chain(&incomplete) {
            if let Unit::Target(TargetId(id)) = plan.passes[pass].unit {
                lists.incomplete.insert(id as usize);
            }
        }
        let before = missing.len();
        // What a generator writes is of no use unless all of it is there.
        let incomplete = incomplete.into_iter().map(|pass| (pass, false));
        for (pass, has_failed) in failed
            .into_iter()
            .map(|pass| (pass, true))
            .chain(incomplete)
        {
            let LogicalPass { unit, uses, .. } = &plan.passes[pass];
            let is_generator = lists.is_generator(*unit);
            for it in uses.iter().filter(|it| it.writes) {
                // Otherwise what was there before the pass still is.
                if !(is_generator || has_failed && !it.reads) {
                    continue;
                }
                missing.insert(it.resource);
                if let Some(key) = self.stable_key(it.resource) {
                    ctx.viewport.note_output_missing(key);
                }
            }
        }
        if missing.len() != before {
            lists.leave_out_prepared(plan, list_passes, missing, ctx.viewport);
        }
    }

    /// The sources that passes of their author draw in this schedule, whether
    /// their output is kept, and the output.
    fn scheduled_gpu_paint_passes(
        &self,
        schedule: &Schedule,
    ) -> Vec<(GpuPaintSource, bool, ResourceId)> {
        if self.gpu_paint_passes.is_empty() {
            return Vec::new();
        }
        let spans = schedule.plan.resource_spans.iter();
        let used: FxHashSet<_> = spans.map(|span| span.resource).collect();
        let sources = self.gpu_paint_passes.iter();
        sources
            .filter_map(|(source, is_kept)| {
                let output = *self.gpu_paint_sources.get(&source.id.get())?;
                let output = self.resource_id(ResourceHandle::Texture(output));
                used.contains(&output)
                    .then(|| (source.clone(), *is_kept, output))
            })
            .collect()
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

    /// Records those `passes` of a step that can be.
    fn execute_scheduled_step(
        &mut self,
        schedule: &Schedule,
        list_passes: &FxHashMap<usize, PreparedListPass>,
        lists: &[CommandList],
        step: &ExecuteStep,
        passes: &[usize],
        clear_values: &ClearValues,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Result<Outcome, FrameGraphError> {
        let group = match step {
            ExecuteStep::Compute { pass } | ExecuteStep::Transfer { pass } => {
                let index = self.graph_pass(schedule, *pass)?;
                let result = if matches!(step, ExecuteStep::Compute { .. }) {
                    self.execute_compute_pass(index, ctx, timings)
                } else {
                    self.execute_transfer_pass(index, ctx, timings)
                };
                let mut outcome = Outcome::default();
                if let Err(error) = result {
                    let name = self.passes[index].pass.name();
                    report_failed_pass(ctx.viewport, name, &format!("{error:?}"));
                    outcome.failed.push(*pass);
                }
                return Ok(outcome);
            }
            ExecuteStep::Render(group) => group,
        };
        let mut recorded = Vec::with_capacity(passes.len());
        for &pass in passes {
            recorded.push(match schedule.plan.passes[pass].unit {
                Unit::Work(_) => {
                    let index = self.graph_pass(schedule, pass)?;
                    let name = self.passes[index].pass.name();
                    (pass, name, RecordedPass::Graph(index))
                }
                Unit::Target(TargetId(id)) => {
                    // Without anything prepared there is nothing to draw.
                    let Some(prepared) = list_passes.get(&pass) else {
                        continue;
                    };
                    let list = &lists[id as usize];
                    (pass, LIST_PASS_NAME, RecordedPass::List(list, prepared))
                }
            });
        }
        let all_failed = || Outcome {
            failed: passes.to_vec(),
            ..Outcome::default()
        };
        let names = || {
            let names: Vec<_> = recorded.iter().map(|&(_, name, _)| name).collect();
            names.join(", ")
        };
        // Passes sharing a render pass have the same attachments.
        if let Some(mismatch) = group
            .passes
            .first()
            .and_then(|pass| schedule.mismatches.get(pass))
        {
            let reason = format!("its attachments do not fit together: {mismatch:?}");
            report_skipped_passes(ctx, &names(), &reason);
            return Ok(all_failed());
        }
        let draws_surface = group
            .ops
            .colors
            .iter()
            .any(|color| color.resource == ResourceId::SurfaceColor);
        if draws_surface && !ctx.viewport.acquire_frame_surface() {
            return Err(FrameGraphError::SurfaceUnavailable);
        }
        let outcome =
            self.record_scheduled_group(&recorded, &group.ops, clear_values, ctx, timings);
        Ok(outcome.unwrap_or_else(|| {
            report_failed_pass(ctx.viewport, &names(), "what it draws into is missing");
            all_failed()
        }))
    }

    /// Records the passes into one render pass. `None` if there is no
    /// attachment, or no frame, to draw into.
    fn record_scheduled_group(
        &mut self,
        passes: &[(usize, &'static str, RecordedPass<'_>)],
        ops: &RenderPassOps,
        clear_values: &ClearValues,
        ctx: &mut RecordContext<'_, '_>,
        timings: &mut PassTimingCollector,
    ) -> Option<Outcome> {
        let color_views: Vec<_> = ops
            .colors
            .iter()
            .map(|color| color_attachment_views(ctx, color))
            .collect::<Option<_>>()?;
        let depth_stencil_view = match ops.depth_stencil {
            Some(depth_stencil) => {
                // As for `ResourceSpan::is_scratch`, but the surface's is one
                // texture whatever the other render passes do with it.
                let is_scratch = depth_stencil.is_scratch()
                    && passes
                        .iter()
                        .all(|(_, _, pass)| matches!(pass, RecordedPass::List(..)));
                let resource = depth_stencil.resource;
                let scratch = (is_scratch && resource == ResourceId::SurfaceDepthStencil)
                    .then(|| ctx.viewport.scratch_depth_stencil_view())
                    .flatten();
                Some(match scratch {
                    Some(view) => view,
                    None => depth_stencil_attachment_view(ctx, resource)?,
                })
            }
            None => None,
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
        let depth_stencil_attachment =
            ops.depth_stencil
                .zip(depth_stencil_view.as_ref())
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
        let encoder = ctx.viewport.frame_parts()?.encoder as *mut wgpu::CommandEncoder;
        // SAFETY: the encoder belongs to the frame, which stays open while
        // its passes are recorded, and they only reach it through the render
        // pass.
        let encoder = unsafe { &mut *encoder };
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("FrameGraph GraphicsGroup"),
            color_attachments: &color_attachments,
            depth_stencil_attachment,
            ..Default::default()
        });
        crate::ui::work_profile::count(|p| p.render_passes_begun += 1);

        // Shared by the passes of this render pass, and by no others.
        let mut buffer_bindings = GraphicsBufferBindings::default();
        let mut rect_batch = RectDrawBatch::default();
        let mut outcome = Outcome::default();
        for &(pass, name, recorded) in passes {
            let started_at = timings.start();
            let left_out = ctx.viewport.left_out_count();
            let result = catch_unwind(AssertUnwindSafe(|| {
                let mut graphics_ctx = GraphicsRecordContext::new(ctx);
                let mut pass_ctx = GraphicsCtx::new(
                    &mut graphics_ctx,
                    &mut render_pass,
                    &mut buffer_bindings,
                    &mut rect_batch,
                );
                match recorded {
                    RecordedPass::Graph(index) => {
                        #[cfg(test)]
                        execution_failure_test_support::enter(Stage::Record);
                        self.passes[index].pass.execute_graphics(&mut pass_ctx);
                    }
                    RecordedPass::List(list, prepared) => {
                        list.execute(&prepared.runs, &prepared.target, &mut pass_ctx);
                    }
                }
            }));
            crate::ui::work_profile::count(|p| p.graphics_passes_recorded += 1);
            timings.record(name, started_at);
            let has_failed = std::mem::take(&mut ctx.execution_failed);
            let reason = match &result {
                Err(payload) => Some(panic_message(&**payload)),
                Ok(()) if has_failed => Some("something it needs is missing"),
                Ok(()) => None,
            };
            if let Some(reason) = reason {
                report_failed_pass(ctx.viewport, name, reason);
                // It may have stopped halfway through binding.
                buffer_bindings = GraphicsBufferBindings::default();
                outcome.failed.push(pass);
            } else if ctx.viewport.left_out_count() != left_out {
                outcome.incomplete.push(pass);
            }
        }
        rect_batch.flush(&mut render_pass);
        Some(outcome)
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

    /// The persistent textures the schedule draws or reads.
    #[cfg(any(test, feature = "renderer-test-support"))]
    pub(crate) fn scheduled_persistent_textures(
        &self,
        scheduled: &ScheduledGraph,
    ) -> Vec<(PersistentTextureKey, TextureDesc)> {
        let spans = scheduled.schedule.plan.resource_spans.iter();
        let used: FxHashSet<_> = spans
            .filter_map(|span| self.stable_key(span.resource))
            .collect();
        self.declared_persistent_textures()
            .filter(|(key, _)| used.contains(key))
            .map(|(key, desc)| (key, desc.clone()))
            .collect()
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

/// What one scheduled pass records into a render pass.
#[derive(Clone, Copy)]
enum RecordedPass<'a> {
    /// The index of a pass added to the graph.
    Graph(usize),
    List(&'a CommandList, &'a PreparedListPass),
}

/// The scheduled passes of a step that did not draw all they were to.
#[derive(Default)]
struct Outcome {
    failed: Vec<usize>,
    /// They left something out themselves.
    incomplete: Vec<usize>,
}

/// Reports a pass that is missing from the frame, which may work when it is
/// tried again.
fn report_failed_pass(viewport: &mut Viewport, name: &str, reason: &str) {
    viewport.report_skipped_render_pass(format!("a render pass failed: {name} ({reason})"));
    viewport.note_missing_work();
}

struct PhaseClock(Instant);

impl PhaseClock {
    fn start() -> Self {
        Self(Instant::now())
    }

    fn lap_ms(&mut self) -> f64 {
        let last = std::mem::replace(&mut self.0, Instant::now());
        (self.0 - last).as_secs_f64() * 1000.0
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
