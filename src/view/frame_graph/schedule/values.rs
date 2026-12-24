//! What a schedule takes straight from the input, every frame.
//!
//! Clear values, texture sizes and stable keys are not in the
//! [`Outline`](super::outline::Outline), so nothing that is kept between
//! frames can depend on them.

use rustc_hash::{FxHashMap, FxHashSet};

use super::attachments::PassAttachments;
use super::command::WriteAccess;
use super::cut::LogicalPass;
use super::error::{AttachmentMismatch, ScheduleError};
use super::input::{
    ItemSource, ListEntry, ResourceDecl, ResourceDesc, ResourceId, ScheduleInput, SequenceItem,
    Unit,
};
use super::order::ExecuteStep;
use crate::view::frame_graph::frame_graph::{AttachmentLoadOp, ResourceLifetime};
use crate::view::render_pass::render_target::transient_extent;

/// What a texture holds when nothing has drawn into it yet.
const EMPTY_COLOR: [f64; 4] = [0.0; 4];
const EMPTY_DEPTH: f32 = 1.0;
const EMPTY_STENCIL: u32 = 0;

/// What the attachments of a pass are cleared to. Only meaningful for those
/// the pass clears.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClearValues {
    /// By color attachment.
    colors: Vec<[f64; 4]>,
    pub depth: f32,
    pub stencil: u32,
}

impl Default for ClearValues {
    /// The values of attachments whose clear is not declared.
    fn default() -> Self {
        Self {
            colors: Vec::new(),
            depth: EMPTY_DEPTH,
            stencil: EMPTY_STENCIL,
        }
    }
}

impl ClearValues {
    pub(crate) fn color(&self, position: usize) -> [f64; 4] {
        self.colors.get(position).copied().unwrap_or(EMPTY_COLOR)
    }
}

/// The input of this frame, looked at through a structure that was made from
/// an equal outline.
pub(super) struct FrameValues<'a> {
    pub(super) input: &'a ScheduleInput,
    /// Positions in `Outline::resources`.
    pub(super) resource_slots: &'a FxHashMap<ResourceId, usize>,
}

pub(super) fn check_stable_keys(input: &ScheduleInput) -> Result<(), ScheduleError> {
    let mut keys = FxHashSet::default();
    for key in input.resources.iter().filter_map(|decl| decl.stable_key) {
        if !keys.insert(key) {
            return Err(ScheduleError::DuplicateStableKey(key));
        }
    }
    Ok(())
}

impl<'a> FrameValues<'a> {
    pub(super) fn decl(&self, id: ResourceId) -> Option<&'a ResourceDecl> {
        // The surface's attachments come before the declared resources.
        let surface_slots = self.resource_slots.len() - self.input.resources.len();
        let slot = *self.resource_slots.get(&id)?;
        self.input.resources.get(slot.checked_sub(surface_slots)?)
    }

    /// The sample count and the size a texture is allocated with, which is
    /// what attachments have to agree on.
    fn samples_and_extent(&self, id: ResourceId) -> Option<(u32, (u32, u32))> {
        if !matches!(id, ResourceId::Declared(_)) {
            let surface = self.input.surface?;
            return Some((surface.sample_count, (surface.width, surface.height)));
        }
        let decl = self.decl(id)?;
        let ResourceDesc::Texture(desc) = &decl.desc else {
            return None;
        };
        let extent = if decl.lifetime == ResourceLifetime::Transient {
            transient_extent(desc)
        } else {
            (desc.width(), desc.height())
        };
        Some((desc.sample_count(), extent))
    }

    /// What keeps the textures from being attached to one render pass.
    fn mismatch(
        &self,
        mut attached: impl Iterator<Item = ResourceId>,
    ) -> Option<AttachmentMismatch> {
        let (samples, extent) = self.samples_and_extent(attached.next()?)?;
        attached.find_map(|other| {
            let (other_samples, other_extent) = self.samples_and_extent(other)?;
            if other_samples != samples {
                Some(AttachmentMismatch::SampleCount(other))
            } else if other_extent != extent {
                Some(AttachmentMismatch::Extent(other))
            } else {
                None
            }
        })
    }

    pub(super) fn check_targets(&self) -> Result<(), ScheduleError> {
        for list in &self.input.targets {
            let attached = std::iter::once(list.color).chain(list.depth_stencil);
            if let Some(mismatch) = self.mismatch(attached) {
                return Err(ScheduleError::MismatchedTarget(list.id, mismatch));
            }
        }
        Ok(())
    }

    /// The passes whose attachments do not fit together, by position in
    /// `passes`. Those are the rewritten ones, because textures of different
    /// sizes no longer matter once the surface takes their place.
    pub(super) fn mismatches(
        &self,
        passes: &[LogicalPass],
    ) -> FxHashMap<usize, AttachmentMismatch> {
        passes
            .iter()
            .enumerate()
            // Targets have been checked.
            .filter(|(_, pass)| matches!(pass.unit, Unit::Work(_)))
            .filter_map(|(position, pass)| {
                let attachments = pass.attachments.as_ref()?;
                Some((position, self.mismatch(attachments.resources())?))
            })
            .collect()
    }

    /// The clear values of each step.
    pub(super) fn step_clear_values(
        &self,
        passes: &[LogicalPass],
        steps: &[ExecuteStep],
    ) -> Vec<ClearValues> {
        steps
            .iter()
            .map(|step| match step {
                // Only the first pass of a render pass can clear.
                ExecuteStep::Render(group) => group
                    .passes
                    .first()
                    .map_or_else(ClearValues::default, |&first| {
                        self.clear_values(&passes[first])
                    }),
                ExecuteStep::Compute { .. } | ExecuteStep::Transfer { .. } => {
                    ClearValues::default()
                }
            })
            .collect()
    }

    pub(super) fn clear_values(&self, pass: &LogicalPass) -> ClearValues {
        let mut values = ClearValues::default();
        let attachments = pass.attachments.as_ref();
        if !attachments.is_some_and(PassAttachments::clears) {
            return values;
        }
        let work = match pass.source {
            ItemSource::Entry { target, entry } => {
                match &self.input.targets[target].entries[entry] {
                    ListEntry::Clear(clear) => {
                        values.colors.extend(clear.color);
                        values.depth = clear.depth.unwrap_or(EMPTY_DEPTH);
                        values.stencil = clear.stencil.unwrap_or(EMPTY_STENCIL);
                        return values;
                    }
                    ListEntry::Command(work) | ListEntry::Composite { work, .. } => work.as_ref(),
                    ListEntry::Plain { .. } => return values,
                }
            }
            ItemSource::Generator(position) => &self.input.generators[position],
            ItemSource::Pass(position) => match &self.input.sequence[position] {
                SequenceItem::Pass(work) => work,
                SequenceItem::Target(_) => return values,
            },
        };
        for write in &work.desc.resources.writes {
            match write.access {
                WriteAccess::Color(ops) => values.colors.push(match ops.load_op {
                    AttachmentLoadOp::Clear(color) => color,
                    AttachmentLoadOp::Load => EMPTY_COLOR,
                }),
                WriteAccess::Depth {
                    load_op: AttachmentLoadOp::Clear(depth),
                    ..
                } => values.depth = depth,
                WriteAccess::Stencil {
                    load_op: AttachmentLoadOp::Clear(stencil),
                    ..
                } => values.stencil = stencil,
                _ => {}
            }
        }
        values
    }
}
