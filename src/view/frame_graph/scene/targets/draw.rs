//! Puts the planned targets into a graph, one command list for each.

use rustc_hash::FxHashMap;

use super::raster::Raster;
use super::retain::{TargetTexture, TargetUse};
use super::{Composite, Draw, DrawState, Entry, Layer, Mask, Targets};
use crate::view::frame_graph::render_command::DrawCompositeLayer;
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::{TextureDesc, TextureHandle};
use crate::view::frame_graph::{FrameGraph, PersistentTextureKey};
use crate::view::render_pass::composite_layer_pass::{
    CompositeLayerInput, CompositeLayerParams, LayerIn,
};
use crate::view::render_pass::draw_rect_pass::{
    DrawRectInput, DrawRectOutput, DrawRectPass, RectPassParams, RectRenderMode,
};
use crate::view::render_pass::render_target::{GraphicsPassContext, GraphicsPassScissor};
use crate::view::render_pass::text_pass::TextOriginTranslation;
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams, TextureCompositePass,
};

const TRANSPARENT: [f64; 4] = [0.0; 4];

/// What a scene's commands draw from.
pub(crate) trait SceneCommand {
    fn draw(&self, graph: &mut FrameGraph, brush: &Brush);
}

/// Where and how a command is drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Brush {
    pub target: TargetId,
    /// Physical pixels per logical pixel of the target.
    pub scale: f32,
    pub state: DrawState,
}

impl Brush {
    /// From the command's coordinates into the target.
    pub(crate) fn translation(&self) -> TextOriginTranslation {
        let DrawState {
            placement, delta, ..
        } = self.state;
        TextOriginTranslation::new([placement.origin, placement.snap, Some(delta)])
    }

    pub(crate) fn pass_context(&self) -> GraphicsPassContext {
        pass_context(self.state.scissor, self.state.stencil)
    }
}

/// The texture of a target. Every target has the format of the root.
pub(crate) fn target_texture(raster: &Raster, format: wgpu::TextureFormat) -> TextureDesc {
    let surface = Surface {
        size: raster.size,
        scale: raster.scale,
    };
    surface.texture(format, "Scene Target")
}

/// Fills a list for every target that `uses`, one for each of them, has
/// drawn, and `root` with what the root target shows.
pub(crate) fn draw<C: SceneCommand>(
    graph: &mut FrameGraph,
    scene: &Scene<C>,
    (targets, uses): (&Targets, &[TargetUse]),
    view: &View,
    root: TargetId,
    format: wgpu::TextureFormat,
) {
    let mut drawer = Drawer {
        graph,
        scene,
        format,
        textures: FxHashMap::default(),
    };
    // A target is composited by a later one, or by the root.
    for (target, &target_use) in targets.targets.iter().zip(uses) {
        let raster = &target.raster;
        let desc = target_texture(raster, format);
        let texture = match target_use {
            TargetUse::Skip => continue,
            TargetUse::Draw(None) => drawer.graph.declare_texture::<()>(desc),
            TargetUse::Draw(Some(kept)) | TargetUse::Reuse(kept) => {
                let key = PersistentTextureKey::from(kept);
                drawer
                    .graph
                    .declare_persistent_texture_internal::<()>(desc, key)
            }
        };
        let Some(texture) = texture.handle() else {
            continue;
        };
        drawer.textures.insert(target.key, texture);
        if let TargetUse::Draw(_) = target_use {
            let surface = Surface {
                size: raster.size,
                scale: raster.scale,
            };
            let list = drawer.graph.add_target(texture, TRANSPARENT);
            drawer.entries(&target.entries, list, surface);
        }
    }
    let surface = Surface {
        size: view.target_size,
        scale: view.scale,
    };
    drawer.entries(&targets.root, root, surface);
}

struct Drawer<'a, C> {
    graph: &'a mut FrameGraph,
    scene: &'a Scene<C>,
    format: wgpu::TextureFormat,
    /// Of the targets that can be shown.
    textures: FxHashMap<SectionKey, TextureHandle>,
}

#[derive(Clone, Copy)]
struct Surface {
    size: [u32; 2],
    scale: f32,
}

impl Surface {
    fn texture(self, format: wgpu::TextureFormat, label: &str) -> TextureDesc {
        let [width, height] = self.size;
        TextureDesc::new(width, height, format, wgpu::TextureDimension::D2)
            .with_raster_scale(self.scale)
            .with_label(label)
            .with_exact_extent()
    }
}

impl From<TargetTexture> for PersistentTextureKey {
    fn from(TargetTexture(id): TargetTexture) -> Self {
        Self::SceneTarget(id)
    }
}

impl<C: SceneCommand> Drawer<'_, C> {
    fn entries(&mut self, entries: &[Entry], target: TargetId, surface: Surface) {
        for entry in entries {
            match entry {
                Entry::Draw(draw) => self.command(draw, target, surface),
                Entry::PushMask(mask) => {
                    self.mask(mask, target, surface, DrawRectPass::set_stencil_increment);
                }
                Entry::PopMask(mask) => {
                    self.mask(mask, target, surface, DrawRectPass::set_stencil_decrement);
                }
                Entry::Composite(composite) => self.composite(composite, target),
                Entry::Layer(layer) => self.layer(layer, target, surface),
            }
        }
    }

    fn command(&mut self, draw: &Draw, target: TargetId, surface: Surface) {
        let Some(command) = self.scene.command(draw.command) else {
            return;
        };
        let brush = Brush {
            target,
            scale: surface.scale,
            state: draw.state,
        };
        command.params.draw(self.graph, &brush);
    }

    /// `count` says what becomes of the stencil inside.
    fn mask(
        &mut self,
        mask: &Mask,
        target: TargetId,
        surface: Surface,
        count: fn(&mut DrawRectPass, u8),
    ) {
        let brush = Brush {
            target,
            scale: surface.scale,
            state: mask.state,
        };
        let mut params = RectPassParams {
            position: brush.translation().apply([mask.rect.x, mask.rect.y]),
            size: [mask.rect.width, mask.rect.height],
            opacity: 1.0,
            ..Default::default()
        };
        params.set_border_radii(mask.radii);
        let input = DrawRectInput {
            pass_context: brush.pass_context(),
            ..Default::default()
        };
        let mut rect = DrawRectPass::new(params, input, DrawRectOutput::default());
        rect.set_render_mode(RectRenderMode::FillOnly);
        rect.set_color_write_enabled(false);
        count(&mut rect, mask.state.stencil);
        self.graph.draw_rect(target, rect);
    }

    fn composite(&mut self, composite: &Composite, target: TargetId) {
        let Some(&source) = self.textures.get(&composite.target) else {
            return;
        };
        let pass_context = pass_context(composite.scissor, composite.stencil);
        let Some(quad) = composite.quad else {
            let [x, y, width, height] = composite.destination;
            let layer = layer(
                source,
                [[x, y], [width, height]],
                composite.origin,
                composite.opacity,
                pass_context,
            );
            self.graph.draw_layer(target, layer);
            return;
        };
        let params = TextureCompositeParams {
            bounds: composite.destination,
            quad_positions: Some(quad),
            uv_bounds: Some(composite.source),
            source_is_premultiplied: true,
            opacity: composite.opacity,
            ..Default::default()
        };
        let input = TextureCompositeInput::from_render_target(
            InSlot::with_handle(source),
            Default::default(),
            pass_context,
        );
        self.graph.draw_texture(
            target,
            TextureCompositePass::new(params, input, TextureCompositeOutput::default()),
        );
    }

    fn layer(&mut self, inner: &Layer, target: TargetId, surface: Surface) {
        let desc = surface.texture(self.format, "Scene Mask Layer");
        let Some(texture) = self.graph.declare_texture::<()>(desc).handle() else {
            return;
        };
        let list = self.graph.add_target(texture, TRANSPARENT);
        self.entries(&inner.entries, list, surface);
        let size = surface.size.map(|size| size as f32 / surface.scale);
        let pass_context = pass_context(inner.scissor, inner.stencil);
        let layer = layer(texture, [[0.0; 2], size], [0.0; 2], 1.0, pass_context);
        self.graph.draw_layer(target, layer);
    }
}

/// A texture whose first pixel lands on `origin`, texel for pixel.
fn layer(
    texture: TextureHandle,
    [rect_pos, rect_size]: [[f32; 2]; 2],
    origin: [f32; 2],
    opacity: f32,
    pass_context: GraphicsPassContext,
) -> DrawCompositeLayer {
    DrawCompositeLayer {
        params: CompositeLayerParams {
            rect_pos,
            rect_size,
            corner_radii: [0.0; 4],
            opacity,
            scissor_rect: None,
        },
        input: CompositeLayerInput {
            layer: LayerIn::with_handle(texture),
            pass_context,
            source_physical_origin: Some(origin),
        },
    }
}

fn pass_context(scissor: Option<[u32; 4]>, stencil: u8) -> GraphicsPassContext {
    GraphicsPassContext {
        scissor_rect: scissor.map(GraphicsPassScissor::TargetPhysical),
        // Without a mask around it nothing has to be tested.
        stencil_clip_id: (stencil > 0).then_some(stencil),
        // Whether the target has depth and stencil is up to its list.
        uses_depth_stencil: true,
    }
}
