//! Built-in drawing as typed commands.
//!
//! A [`CommandList`] holds what is drawn into one target, in drawing order.
//! Each kind of command keeps its parameters in an array of its own, so
//! consecutive commands of one kind are prepared and recorded as a slice.
//! The kinds share their geometry, pipelines and recording with the graphics
//! passes that draw the same things.

mod backdrop;
mod composite_layer;
mod held_texts;
mod list;
mod rect;
mod text;
mod texture_composite;

#[cfg(test)]
mod tests;

use super::frame_graph::{PrepareContext, ResourceUsage, TextureAspectState};
use super::schedule::command::{
    CommandResources, CommandTarget, Permits, RenderCommandDesc, ResourceRead,
};
use super::schedule::input::ResourceId;
use super::texture_resource::{TextureDesc, TextureHandle};
use crate::ui::Rect;
use crate::view::render_pass::GraphicsCtx;
use crate::view::render_pass::render_target::DrawTarget;
use crate::view::viewport::Viewport;

pub(crate) use backdrop::DrawBackdrop;
pub(crate) use composite_layer::DrawCompositeLayer;
pub(crate) use list::{CommandList, ListEntries, PreparedRun};
pub(crate) use text::DrawText;

/// One kind of built-in drawing.
///
/// A command that turns out not to be drawable is reported and left out. It
/// never fails the frame.
pub(crate) trait RenderCommandKind {
    /// Names the kind in reports.
    const NAME: &'static str;
    type Params;
    /// A run of commands that is ready to record.
    type Prepared;

    /// Why the command can never be drawn, going by its parameters alone.
    fn defect(params: &Self::Params, textures: &[TextureDesc]) -> Option<&'static str>;

    /// What the command stays within, where that is known. It changes neither
    /// color, depth nor stencil outside.
    fn bounds(params: &Self::Params) -> Option<Rect>;

    /// Whether the command only draws into a target with depth and stencil.
    fn needs_depth_stencil(params: &Self::Params) -> bool;

    /// How the command uses depth and stencil, if the target has them.
    fn access(_params: &Self::Params) -> (TextureAspectState, TextureAspectState) {
        (TextureAspectState::Read, TextureAspectState::Read)
    }

    /// What the scheduler gets to know. If the target attaches depth and
    /// stencil, every pipeline has to match that, so every command names them.
    fn describe(params: &Self::Params, depth_stencil: bool) -> RenderCommandDesc;

    /// Stages everything the run needs, so that recording uploads nothing.
    fn prepare(
        run: &[Self::Params],
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Self::Prepared;

    /// Records the run into the open render pass. Returns false when it had
    /// to leave something out.
    fn execute(
        run: &[Self::Params],
        prepared: &Self::Prepared,
        target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) -> bool;
}

/// Reports a command that is missing from the frame, once per message.
pub(crate) fn report_left_out(viewport: &mut Viewport, command: &str, reason: &str) {
    viewport.report_skipped_render_pass(format!("a {command} command was left out: {reason}"));
}

/// Like [`report_left_out`], for what may work when it is tried again.
fn report_failed(viewport: &mut Viewport, command: &str, reason: &str) {
    report_left_out(viewport, command, &format!("it failed ({reason})"));
    viewport.note_missing_work();
}

/// The description every built-in command starts from.
fn describe_drawing(
    samples: impl IntoIterator<Item = TextureHandle>,
    depth_stencil: Option<(TextureAspectState, TextureAspectState)>,
) -> RenderCommandDesc {
    let mut desc = RenderCommandDesc::new(CommandResources {
        reads: samples
            .into_iter()
            .map(|TextureHandle(id)| ResourceRead {
                resource: ResourceId::Declared(id),
                usage: ResourceUsage::SampledRead,
            })
            .collect(),
        writes: Vec::new(),
        target: CommandTarget::Inherited {
            depth: depth_stencil.map(|(depth, _)| depth),
            stencil: depth_stencil.map(|(_, stencil)| stencil),
        },
    });
    desc.permits = Permits::MERGE | Permits::ORDER_BY_RESOURCES;
    desc.retargetable = true;
    desc
}

/// Why `handle` cannot be sampled as a color texture.
fn sampling_defect(handle: TextureHandle, textures: &[TextureDesc]) -> Option<&'static str> {
    let Some(desc) = textures.get(handle.0 as usize) else {
        return Some("it samples a texture that does not exist");
    };
    desc.format()
        .is_depth_stencil_format()
        .then_some("it samples a depth or stencil texture")
}

fn geometry_defect<'a>(values: impl IntoIterator<Item = &'a f32>) -> Option<&'static str> {
    let finite = values.into_iter().all(|value| value.is_finite());
    (!finite).then_some("its geometry is not finite")
}

/// The smallest rectangle holding both corners of every item.
fn enclosing(corners: impl IntoIterator<Item = [[f32; 2]; 2]>) -> Option<Rect> {
    let [min, max] = corners
        .into_iter()
        .reduce(|[a_min, a_max], [b_min, b_max]| {
            [
                [a_min[0].min(b_min[0]), a_min[1].min(b_min[1])],
                [a_max[0].max(b_max[0]), a_max[1].max(b_max[1])],
            ]
        })?;
    Some(Rect::new(min[0], min[1], max[0] - min[0], max[1] - min[1]))
}
