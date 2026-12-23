//! Command lists added to a graph, and settling them before it compiles.

#[cfg(test)]
mod tests;

use super::*;
use crate::view::frame_graph::render_command::{
    CommandList, DrawCompositeLayer, DrawText, RectBuffers,
};
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::schedule::plan::FinalPlan;

/// How a pass gets its place in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassPlacement {
    /// Where it was added.
    InOrder,
    /// Right before the first work that reads what it writes.
    Generator,
}

/// Drawing that only [`FrameGraph::compile_scheduled`] knows of.
#[derive(Default)]
pub(in crate::view::frame_graph::frame_graph) struct CommandLists {
    /// Indexed by `TargetId`.
    pub(super) targets: Vec<CommandList>,
    /// The list drawing each color texture.
    pub(super) targets_by_color: FxHashMap<TextureHandle, TargetId>,
    /// Lists to draw before the pass with this index, in order.
    pub(super) placements: Vec<(usize, TargetId)>,
    /// Indices of the passes that are generators.
    pub(super) generators: FxHashSet<usize>,
    pub(super) reusable_gpu_paint_sources: FxHashSet<u64>,
    /// Indices of the lists that something was left out of.
    pub(super) incomplete: FxHashSet<usize>,
    /// Something was added to a list the graph does not have.
    lost_command: bool,
    rect_buffers: RectBuffers,
}

impl CommandLists {
    /// Leaves out composites that would draw a list into itself, directly or
    /// through others.
    fn break_cycles(&mut self, viewport: &mut Viewport) {
        // Drawing a single list into itself has been left out already.
        if self.targets.len() < 2 {
            return;
        }
        #[derive(Clone, Copy, PartialEq)]
        enum Visit {
            Waiting,
            Open,
            Done,
        }
        let mut visits = vec![Visit::Waiting; self.targets.len()];
        for root in 0..self.targets.len() {
            if visits[root] != Visit::Waiting {
                continue;
            }
            visits[root] = Visit::Open;
            // Lists nest as deep as the scene does.
            let mut stack = vec![(root, 0)];
            while let Some((target, next)) = stack.last_mut() {
                let (target, position) = (*target, *next);
                if position == self.targets[target].len() {
                    visits[target] = Visit::Done;
                    stack.pop();
                    continue;
                }
                *next += 1;
                let child = self.targets[target].child(position, &self.targets_by_color);
                let Some(TargetId(child)) = child else {
                    continue;
                };
                let child = child as usize;
                match visits[child] {
                    Visit::Done => {}
                    Visit::Waiting => {
                        visits[child] = Visit::Open;
                        stack.push((child, 0));
                    }
                    Visit::Open => {
                        *next -= 1;
                        self.incomplete.insert(target);
                        self.targets[target].leave_out(viewport, |_, candidate| {
                            (candidate == position).then_some("it draws a target into itself")
                        });
                    }
                }
            }
        }
    }

    pub(super) fn is_generator(&self, unit: Unit) -> bool {
        match unit {
            Unit::Work(WorkId(id)) => self.generators.contains(&(id as usize)),
            Unit::Target(_) => false,
        }
    }

    /// As leaving the commands out that sample one of the `missing`
    /// resources, once they are prepared.
    pub(super) fn leave_out_prepared(
        &mut self,
        plan: &FinalPlan,
        list_passes: &mut FxHashMap<usize, PreparedListPass>,
        missing: &FxHashSet<ResourceId>,
        viewport: &mut Viewport,
    ) {
        let is_missing = |TextureHandle(id)| missing.contains(&ResourceId::Declared(id));
        for (&pass, prepared) in list_passes {
            let Unit::Target(TargetId(id)) = plan.passes[pass].unit else {
                continue;
            };
            let list = &self.targets[id as usize];
            if list.leave_out_prepared(&mut prepared.runs, is_missing, viewport) {
                self.incomplete.insert(id as usize);
            }
        }
    }

    /// The textures that do not hold what was planned, when `drawn` is all
    /// that was drawn: of the lists that were not, of those that something
    /// was left out of, and of every list that shows one of these.
    pub(super) fn incomplete_textures(
        &self,
        drawn: impl Iterator<Item = Unit>,
    ) -> Vec<TextureHandle> {
        let mut undrawn: FxHashSet<_> = (0..self.targets.len()).collect();
        for unit in drawn {
            if let Unit::Target(TargetId(id)) = unit {
                undrawn.remove(&(id as usize));
            }
        }
        if undrawn.is_empty() && self.incomplete.is_empty() {
            return Vec::new();
        }
        let mut shown_by = vec![Vec::new(); self.targets.len()];
        for (index, list) in self.targets.iter().enumerate() {
            for position in 0..list.len() {
                if let Some(TargetId(child)) = list.child(position, &self.targets_by_color) {
                    shown_by[child as usize].push(index);
                }
            }
        }
        let mut incomplete = &self.incomplete | &undrawn;
        let mut open: Vec<_> = incomplete.iter().copied().collect();
        while let Some(index) = open.pop() {
            let new = shown_by[index].iter().copied();
            open.extend(new.filter(|&index| incomplete.insert(index)));
        }
        let lists = incomplete.into_iter().map(|index| &self.targets[index]);
        lists.map(|list| list.color).collect()
    }
}

impl FrameGraph {
    /// What an earlier graph returned from [`Self::take_rect_buffers`]. Only
    /// targets added from now on use it.
    pub(crate) fn set_rect_buffers(&mut self, buffers: RectBuffers) {
        self.command_lists.rect_buffers = buffers;
    }

    /// Ends drawing: the lists have no rectangles anymore.
    pub(crate) fn take_rect_buffers(&mut self) -> RectBuffers {
        let lists = &mut self.command_lists;
        let mut buffers = std::mem::take(&mut lists.rect_buffers);
        buffers.reclaim(&mut lists.targets);
        buffers
    }

    /// Starts the command list of the target `color`, which then holds
    /// `clear`, premultiplied, before the first command. A target has a
    /// single list, so asking for it again returns the same one.
    pub(crate) fn add_target(&mut self, color: TextureHandle, clear: [f64; 4]) -> TargetId {
        let lists = &mut self.command_lists;
        *lists.targets_by_color.entry(color).or_insert_with(|| {
            let index = lists.targets.len();
            let rects = lists.rect_buffers.take(index);
            lists.targets.push(CommandList::new(color, clear, rects));
            TargetId(index as u32)
        })
    }

    /// Draws the list after every pass added so far and before any added
    /// later. A list whose target another list composites needs no place of
    /// its own: it is drawn before the first list that does.
    pub(crate) fn place_target(&mut self, target: TargetId) {
        if self.list_mut(target).is_some() {
            let next_pass = self.passes.len();
            self.command_lists.placements.push((next_pass, target));
        }
    }

    pub(crate) fn draw_rect(&mut self, target: TargetId, rect: DrawRectPass) {
        if let Some(list) = self.list_mut(target) {
            list.draw_rect(rect);
        }
    }

    pub(crate) fn draw_text(&mut self, target: TargetId, text: DrawText) {
        if let Some(list) = self.list_mut(target) {
            list.draw_text(text);
        }
    }

    /// Composites a texture into the list. If another list draws the
    /// texture, that one becomes its child.
    pub(crate) fn draw_texture(&mut self, target: TargetId, composite: TextureCompositePass) {
        if let Some(list) = self.list_mut(target) {
            list.draw_texture(composite);
        }
    }

    /// Like [`Self::draw_texture`], for a layer with rounded corners.
    pub(crate) fn draw_layer(&mut self, target: TargetId, layer: DrawCompositeLayer) {
        if let Some(list) = self.list_mut(target) {
            list.draw_layer(layer);
        }
    }

    /// Adds the only pass writing a resource. It runs before the first work
    /// that reads the resource, and not at all if nothing does.
    pub(crate) fn add_generator<P: GraphicsPass + 'static>(&mut self, pass: P) -> PassHandle {
        let handle = self.add_graphics_pass(pass);
        self.command_lists.generators.insert(handle.0);
        handle
    }

    pub(crate) fn add_placed_pass<P: GraphicsPass + 'static>(
        &mut self,
        pass: P,
        placement: PassPlacement,
    ) -> PassHandle {
        match placement {
            PassPlacement::InOrder => self.add_graphics_pass(pass),
            PassPlacement::Generator => self.add_generator(pass),
        }
    }

    /// GPU sources whose persistent texture from an earlier frame is still
    /// what the planned source would produce. Lists show it as it is.
    pub(crate) fn set_reusable_gpu_paint_sources(&mut self, ids: FxHashSet<u64>) {
        self.command_lists.reusable_gpu_paint_sources = ids;
    }

    pub(crate) fn reuses_gpu_paint_source(&self, id: u64) -> bool {
        self.command_lists.reusable_gpu_paint_sources.contains(&id)
            && !self.gpu_paint_source_is_transient(id)
    }

    fn list_mut(&mut self, TargetId(id): TargetId) -> Option<&mut CommandList> {
        let lists = &mut self.command_lists;
        let list = lists.targets.get_mut(id as usize);
        lists.lost_command |= list.is_none();
        list
    }

    /// Removes the commands that cannot be drawn, and gives the lists that
    /// need one a depth and stencil texture.
    pub(super) fn settle_command_lists(&mut self, viewport: &mut Viewport) {
        if std::mem::take(&mut self.command_lists.lost_command) {
            report_left_out(viewport, "drawing", "its command list does not exist");
        }
        let mut lists = std::mem::take(&mut self.command_lists);
        for (index, list) in lists.targets.iter_mut().enumerate() {
            let left_out = list.leave_out(viewport, |list, position| {
                list.defect(position, &self.textures, &lists.targets_by_color)
            });
            if left_out {
                lists.incomplete.insert(index);
            }
        }
        lists.break_cycles(viewport);
        for list in &mut lists.targets {
            list.depth_stencil = list
                .needs_depth_stencil()
                .then(|| self.paired_depth_stencil(list.color))
                .flatten();
        }
        self.command_lists = lists;
    }

    /// The depth and stencil texture of a color texture, which passes added
    /// directly find through the same pairing.
    fn paired_depth_stencil(&mut self, color: TextureHandle) -> Option<TextureHandle> {
        if let Some(AttachmentTarget::Texture(paired)) = self.texture_attachment_pairs.get(&color) {
            return Some(*paired);
        }
        let desc = self.textures.get(color.0 as usize)?.clone();
        let (desc, mut depth_stencil) = transient_target_texture_descriptors(desc);
        let is_transient =
            self.texture_metadata[color.0 as usize].lifetime == ResourceLifetime::Transient;
        if desc.requires_exact_extent() || !is_transient {
            depth_stencil = depth_stencil.with_exact_extent();
        }
        let depth_stencil = self.declare_texture::<()>(depth_stencil).handle()?;
        self.pair_texture_attachment(color, AttachmentTarget::Texture(depth_stencil));
        Some(depth_stencil)
    }

    /// Removes the commands that sample one of the `missing` resources.
    /// Returns whether there was any.
    pub(super) fn leave_out_samplers(
        &mut self,
        missing: &FxHashSet<ResourceId>,
        viewport: &mut Viewport,
    ) -> bool {
        let mut any = false;
        let lists = &mut self.command_lists;
        for (index, list) in lists.targets.iter_mut().enumerate() {
            let left_out = list.leave_out(viewport, |list, position| {
                list.sampled(position)
                    .any(|TextureHandle(id)| missing.contains(&ResourceId::Declared(id)))
                    .then_some("the device cannot provide what it samples")
            });
            if left_out {
                lists.incomplete.insert(index);
                any = true;
            }
        }
        any
    }

    /// Removes what a schedule error is about, if that is a list's drawing or
    /// placement, so that the rest can be scheduled.
    pub(super) fn leave_out_unschedulable(
        &mut self,
        error: &ScheduleError,
        viewport: &mut Viewport,
    ) -> bool {
        let lists = &mut self.command_lists;
        match *error {
            ScheduleError::MissingWriter {
                reader: Unit::Target(TargetId(id)),
                resource: ResourceId::Declared(resource),
            } => lists.targets.get_mut(id as usize).is_some_and(|list| {
                lists.incomplete.insert(id as usize);
                list.leave_out(viewport, |list, position| {
                    list.sampled(position)
                        .any(|texture| texture.0 == resource)
                        .then_some("nothing draws the texture it samples")
                })
            }),
            ScheduleError::TargetDeclaredTwice(target) => {
                let placements = &mut lists.placements;
                let Some(last) = placements.iter().rposition(|&(_, placed)| placed == target)
                else {
                    return false;
                };
                placements.remove(last);
                report_left_out(viewport, "target placement", "the target is already drawn");
                true
            }
            _ => false,
        }
    }
}

/// The descriptors of a color target and of the depth/stencil that goes with it.
fn transient_target_texture_descriptors(color: TextureDesc) -> (TextureDesc, TextureDesc) {
    let depth_label = color
        .label()
        .map(|label| format!("{label} / Depth-Stencil"))
        .unwrap_or_else(|| "Offscreen Depth-Stencil".to_string());
    let depth = TextureDesc::new(
        color.width(),
        color.height(),
        wgpu::TextureFormat::Depth24PlusStencil8,
        wgpu::TextureDimension::D2,
    )
    .with_usage(wgpu::TextureUsages::RENDER_ATTACHMENT)
    .with_sample_count(color.sample_count())
    .with_label(depth_label);
    let depth = match color.raster_scale() {
        Some(scale) => depth.with_raster_scale(scale),
        None => depth,
    };
    (color, depth)
}
