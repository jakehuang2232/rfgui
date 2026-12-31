//! Puts the planned targets into a graph, one command list for each.

use std::rc::Rc;

use glam::{DMat3, DVec2};
use rustc_hash::FxHashMap;

use super::backdrops::{Backdrops, Place};
use super::behind::{self, Behind, BehindBrush, Fade};
use super::drawn_lists::{DrawnLists, Source};
use super::formats::TargetFormats;
use super::raster::Raster;
use super::retain::{TargetTexture, TargetUse};
use super::{Composite, Draw, DrawState, Entry, EntryList, Layer, Mask, Targets};
use crate::view::frame_graph::render_command::DrawCompositeLayer;
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{CommandId, Scene};
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::{TextureDesc, TextureHandle};
use crate::view::frame_graph::{FrameGraph, PersistentTextureKey};
use crate::view::node_arena::NodeKey;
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
    /// Whether it draws the same in every graph. If not, it has something for
    /// its own in the graph it is drawn into.
    fn is_self_contained(&self) -> bool;

    fn draw(&self, graph: &mut FrameGraph, brush: &Brush, backdrops: &mut Backdrops);

    /// Shows what is behind the target of the element, for a command that is
    /// [`backdrop_of`](crate::view::frame_graph::scene::CommandTraits::backdrop_of)
    /// that element.
    fn draw_behind(
        &self,
        _graph: &mut FrameGraph,
        _brush: &BehindBrush,
        _backdrops: &mut Backdrops,
    ) {
    }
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
        translation(&self.state)
    }

    pub(crate) fn pass_context(&self) -> GraphicsPassContext {
        pass_context(self.state.scissor, self.state.stencil)
    }
}

fn translation(state: &DrawState) -> TextOriginTranslation {
    let placement = state.placement;
    TextOriginTranslation::new([placement.origin, placement.snap, Some(state.delta)])
}

/// The texture of a target.
pub(crate) fn target_texture(raster: &Raster, format: wgpu::TextureFormat) -> TextureDesc {
    Surface::of(raster, format).texture("Scene Target")
}

/// Fills a list for every target that `uses`, one for each of them, has
/// drawn, and `root` with what the root target shows. The lists go on from
/// those of the last frame in `drawn`, as far as they are the same.
pub(crate) fn draw<C: SceneCommand>(
    graph: &mut FrameGraph,
    scene: &Scene<C>,
    (targets, uses): (&Targets, &[TargetUse]),
    view: &View,
    root: TargetId,
    formats: &TargetFormats,
    (drawn, backdrops): (&mut DrawnLists, &mut Backdrops),
) {
    let mut drawer = Drawer {
        graph,
        scene,
        textures: FxHashMap::default(),
        behind: FxHashMap::default(),
        owner: None,
        backdrops,
        place: None,
    };
    // A target is composited by a later one, or by the root.
    for (index, (target, &target_use)) in targets.targets.iter().zip(uses).enumerate() {
        // Also of one that only a target which is not drawn again shows.
        if target.looks_behind {
            let behind = behind::behind(scene, target, &drawer.behind);
            drawer.behind.insert(target.key, behind);
        }
        let format = formats.of(index);
        let desc = target_texture(&target.raster, format);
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
        let shown = Shown {
            texture,
            scale: target.raster.scale,
        };
        drawer.textures.insert(target.key, shown);
        if let TargetUse::Draw(_) = target_use {
            let surface = Surface::of(&target.raster, format);
            let list = drawer.graph.add_target(texture, TRANSPARENT);
            drawer.owner = target.looks_behind.then(|| target.key.group.owner());
            drawer.list(drawn, Some(target.key), &target.entries, list, surface);
        }
    }
    let surface = Surface {
        size: view.target_size,
        scale: view.scale,
        format: formats.root,
    };
    drawer.owner = None;
    drawer.list(drawn, None, &targets.root, root, surface);
}

struct Drawer<'a, C> {
    graph: &'a mut FrameGraph,
    scene: &'a Scene<C>,
    /// Of the targets that can be shown.
    textures: FxHashMap<SectionKey, Shown>,
    /// Of those that leave something to their receiver.
    behind: FxHashMap<SectionKey, Vec<Behind>>,
    /// Looks past the target that is being drawn.
    owner: Option<NodeKey>,
    backdrops: &'a mut Backdrops,
    /// The target and the entry of it that is being drawn. A layer has none.
    place: Option<(Option<SectionKey>, usize)>,
}

#[derive(Clone, Copy)]
struct Shown {
    texture: TextureHandle,
    scale: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Surface {
    size: [u32; 2],
    scale: f32,
    format: wgpu::TextureFormat,
}

impl Surface {
    fn of(raster: &Raster, format: wgpu::TextureFormat) -> Self {
        Self {
            size: raster.size,
            scale: raster.scale,
            format,
        }
    }

    fn texture(self, label: &str) -> TextureDesc {
        let [width, height] = self.size;
        TextureDesc::new(width, height, self.format, wgpu::TextureDimension::D2)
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
    /// Fills the list of the target `key`, or of the root target.
    fn list(
        &mut self,
        drawn: &mut DrawnLists,
        key: Option<SectionKey>,
        entries: &EntryList,
        target: TargetId,
        surface: Surface,
    ) {
        let source = match drawn.take(key) {
            Some((last, source)) => {
                let Some(list) = self.graph.list_mut(target) else {
                    return;
                };
                list.resume(last);
                source.and_then(|source| self.revise(source, key, entries, target, surface))
            }
            None => None,
        };
        let source = source.unwrap_or_else(|| self.draw_all(key, entries, target, surface));
        drawn.note(target, key, source);
    }

    fn draw_all(
        &mut self,
        key: Option<SectionKey>,
        entries: &EntryList,
        target: TargetId,
        surface: Surface,
    ) -> Source {
        if let Some(list) = self.graph.list_mut(target) {
            list.clear();
        }
        let mut source = Source::new(entries, surface);
        for (index, entry) in entries.iter().enumerate() {
            self.place = Some((key, index));
            if !self.entry(entry, target, surface) {
                source.attached.push(index);
            }
            let list = self.graph.list_mut(target);
            source.ends.push(list.map_or(0, |list| list.len()));
        }
        source
    }

    /// Makes the list, which was drawn from `source`, what drawing it from
    /// `entries` would. `None` if it cannot be.
    fn revise(
        &mut self,
        mut source: Source,
        key: Option<SectionKey>,
        entries: &EntryList,
        target: TargetId,
        surface: Surface,
    ) -> Option<Source> {
        for index in source.outdated(entries, surface)? {
            let entry = entries.get(index)?;
            self.graph
                .list_mut(target)?
                .begin_revision(source.commands(index)?);
            self.place = Some((key, index));
            let was_attached = source.attached.binary_search(&index).is_ok();
            let is_attached = !self.entry(entry, target, surface);
            if !self.graph.list_mut(target)?.end_revision() || is_attached != was_attached {
                return None;
            }
        }
        self.graph.list_mut(target)?.number_opaque_rects();
        source.entries = Rc::clone(&entries.entries);
        Some(source)
    }

    /// Returns whether the entry draws the same in every graph.
    fn entry(&mut self, entry: &Entry, target: TargetId, surface: Surface) -> bool {
        match entry {
            Entry::Draw(draw) => return self.command(draw, target, surface),
            Entry::PushMask(mask) => {
                self.mask(mask, target, surface, DrawRectPass::set_stencil_increment);
            }
            Entry::PopMask(mask) => {
                self.mask(mask, target, surface, DrawRectPass::set_stencil_decrement);
            }
            Entry::Composite(composite) => {
                self.composite(composite, target, surface);
                return false;
            }
            Entry::Layer(layer) => {
                self.layer(layer, target, surface);
                return false;
            }
        }
        true
    }

    fn command(&mut self, draw: &Draw, target: TargetId, surface: Surface) -> bool {
        let Some(command) = self.scene.command(draw.command) else {
            return true;
        };
        // The receiver draws it.
        if self.owner.is_some() && command.traits.backdrop_of == self.owner {
            return false;
        }
        let brush = Brush {
            target,
            scale: surface.scale,
            state: draw.state,
        };
        if command.traits.backdrop_of.is_some() {
            let place = place_of(self.place, draw.command, true);
            self.backdrops.set_place(place);
        }
        command.params.draw(self.graph, &brush, self.backdrops);
        command.params.is_self_contained()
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

    /// Draws what is behind the target that `composite` shows.
    fn draw_behind(
        &mut self,
        composite: &Composite,
        shown: Shown,
        target: TargetId,
        surface: Surface,
        pass_context: GraphicsPassContext,
    ) {
        // The receiver of this target draws it.
        if self.owner == Some(composite.target.group.owner()) {
            return;
        }
        let Some(all) = self.behind.get(&composite.target) else {
            return;
        };
        let is_alone = all.len() == 1;
        let Some(mapping) = behind::mapping(composite) else {
            return;
        };
        let scaled = |scale: f32| DMat3::from_scale(DVec2::splat(scale.into()));
        let to_pixels = scaled(surface.scale) * mapping;
        for behind in all {
            let Some(command) = self.scene.command(behind.command) else {
                continue;
            };
            let place = place_of(self.place, behind.command, is_alone);
            self.backdrops.set_place(place);
            let total = composite.opacity * behind.opacity;
            let brush = BehindBrush {
                target,
                pass_context,
                translation: translation(&behind.state),
                to_pixels: to_pixels * behind.to_target,
                fade: (total < 1.0).then(|| Fade {
                    texture: shown.texture,
                    to_texels: scaled(shown.scale) * to_pixels.inverse(),
                    opacity: composite.opacity,
                    total,
                }),
            };
            command
                .params
                .draw_behind(self.graph, &brush, self.backdrops);
        }
    }

    fn composite(&mut self, composite: &Composite, target: TargetId, surface: Surface) {
        let Some(&shown) = self.textures.get(&composite.target) else {
            return;
        };
        let source = shown.texture;
        let pass_context = pass_context(composite.scissor, composite.stencil);
        self.draw_behind(composite, shown, target, surface, pass_context);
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
        let desc = surface.texture("Scene Mask Layer");
        let Some(texture) = self.graph.declare_texture::<()>(desc).handle() else {
            return;
        };
        let list = self.graph.add_target(texture, TRANSPARENT);
        let place = self.place.take();
        for entry in &inner.entries {
            self.entry(entry, list, surface);
        }
        self.place = place;
        let size = surface.size.map(|size| size as f32 / surface.scale);
        let pass_context = pass_context(inner.scissor, inner.stencil);
        let layer = layer(texture, [[0.0; 2], size], [0.0; 2], 1.0, pass_context);
        self.graph.draw_layer(target, layer);
    }
}

fn place_of(
    place: Option<(Option<SectionKey>, usize)>,
    command: CommandId,
    is_alone: bool,
) -> Option<Place> {
    place.map(|(target, index)| Place {
        target,
        index,
        command,
        is_alone,
    })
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
