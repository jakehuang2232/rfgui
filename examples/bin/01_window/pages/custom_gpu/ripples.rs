//! The smallest useful element with a shader of its own: a picture that three
//! numbers describe, drawn again only when one of them changes.

use crate::doc::{Amount, Example, Settings};
use crate::rfgui::style::{Border, Length};
use crate::rfgui::ui::{
    FromPropValue, PropValue, RsxElementNode, RsxNode, component, rsx, use_state,
};
use crate::rfgui::view::base_component::{
    BoxModelSnapshot, DirtyFlags, ElementTrait, EventTarget, LayoutConstraints, LayoutPlacement,
    Layoutable, PaintResourcePreparationContext,
};
use crate::rfgui::view::fiber_work::{ApplyContext, PropApplyOutcome};
use crate::rfgui::view::gpu_paint::{GpuPaintProgram, GpuPaintSource, GpuPaintSourceId};
use crate::rfgui::view::{
    BuildCtx, Element, ElementDescriptor, HostBuilder, NodeArena, NodeKey, host_builder_node,
};
use crate::rfgui_components::use_theme;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

/// One triangle that is large enough to cover the whole element.
const CORNERS: [[f32; 2]; 3] = [[-1.0, -1.0], [3.0, -1.0], [-1.0, 3.0]];

fn program() -> Arc<GpuPaintProgram> {
    static PROGRAM: OnceLock<Arc<GpuPaintProgram>> = OnceLock::new();
    let build = || {
        let corner = wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        };
        GpuPaintProgram::new(
            include_str!("ripples.wgsl").into(),
            size_of_val(&CORNERS[0]) as u64,
            wgpu::VertexStepMode::Vertex,
            Arc::from([corner]),
        )
        .expect("the shader keeps to the rules for sources")
    };
    PROGRAM.get_or_init(build).clone()
}

/// The element. It takes all the room its parent has.
struct RipplesCanvas {
    id: u64,
    parent_id: Option<u64>,
    rings: f32,
    arms: f32,
    offset: (f32, f32),
    position: (f32, f32),
    size: (f32, f32),
    dirty: DirtyFlags,
    source_id: GpuPaintSourceId,
    source: Option<GpuPaintSource>,
    /// The uniforms and the scale that `source` was made from.
    drawn: Option<([f32; 4], f32)>,
    revision: u64,
}

impl RipplesCanvas {
    fn set(&mut self, name: &str, value: PropValue) -> bool {
        let Ok(value) = f64::from_prop_value(value) else {
            return false;
        };
        match name {
            "rings" => self.rings = value as f32,
            "arms" => self.arms = value.round() as f32,
            _ => return false,
        }
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
        true
    }

    fn is_visible(&self) -> bool {
        self.size.0 > 0.0 && self.size.1 > 0.0
    }
}

impl Layoutable for RipplesCanvas {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }

    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        if !self.is_visible() {
            self.source = None;
            self.drawn = None;
            return;
        }
        let scale = context.device_scale;
        let extent = [
            (self.size.0 * scale).ceil() as u32,
            (self.size.1 * scale).ceil() as u32,
        ];
        let uniforms = [extent[0] as f32, extent[1] as f32, self.rings, self.arms];
        if self.drawn == Some((uniforms, scale)) {
            // The engine still has the picture of this revision.
            return;
        }
        self.drawn = Some((uniforms, scale));
        self.revision += 1;
        self.source = GpuPaintSource::new(
            self.source_id,
            self.revision,
            extent,
            scale,
            program(),
            Arc::from(bytemuck::bytes_of(&uniforms)),
            Arc::from(bytemuck::cast_slice(&CORNERS)),
            CORNERS.len() as u32,
            1,
        )
        .ok();
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
    }

    fn measure(&mut self, constraints: LayoutConstraints, _arena: &mut NodeArena) {
        self.size = (
            constraints.percent_base_width.unwrap_or(0.0),
            constraints.percent_base_height.unwrap_or(0.0),
        );
        self.dirty = self.dirty.without(DirtyFlags::LAYOUT);
    }

    fn place(&mut self, placement: LayoutPlacement, _arena: &mut NodeArena) {
        self.position = (placement.parent_x, placement.parent_y);
        self.dirty = self.dirty.without(
            DirtyFlags::PLACE
                .union(DirtyFlags::BOX_MODEL)
                .union(DirtyFlags::HIT_TEST),
        );
    }

    fn measured_size(&self) -> (f32, f32) {
        self.size
    }

    fn set_layout_width(&mut self, width: f32) {
        self.size.0 = width;
    }

    fn set_layout_height(&mut self, height: f32) {
        self.size.1 = height;
    }

    fn inline_relative_position(&self) -> (f32, f32) {
        self.offset
    }

    fn set_layout_offset(&mut self, x: f32, y: f32) {
        self.offset = (x, y);
    }
}

impl EventTarget for RipplesCanvas {}

impl ElementTrait for RipplesCanvas {
    fn stable_id(&self) -> u64 {
        self.id
    }

    fn parent_id(&self) -> Option<u64> {
        self.parent_id
    }

    fn set_parent_id(&mut self, id: Option<u64>) {
        self.parent_id = id;
    }

    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: self.id,
            parent_id: self.parent_id,
            x: self.position.0,
            y: self.position.1,
            width: self.size.0,
            height: self.size.1,
            border_radius: 0.0,
            should_render: self.is_visible(),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn apply_prop(
        &mut self,
        _arena: &mut NodeArena,
        _key: NodeKey,
        _context: &ApplyContext<'_>,
        name: &'static str,
        value: PropValue,
    ) -> PropApplyOutcome {
        if self.set(name, value) {
            PropApplyOutcome::Applied
        } else {
            PropApplyOutcome::DecodeFailed(name)
        }
    }

    fn prepared_gpu_paint_source(&self) -> Option<&GpuPaintSource> {
        self.source.as_ref()
    }

    fn retained_paint_signature(&self) -> u64 {
        self.source.as_ref().map_or(0, GpuPaintSource::revision)
    }

    fn retained_paint_signature_is_complete(&self) -> bool {
        self.source.is_some() || !self.is_visible()
    }

    fn supports_retained_command_replay(&self) -> bool {
        true
    }

    fn local_dirty_flags(&self) -> DirtyFlags {
        self.dirty
    }

    fn clear_local_dirty_flags(&mut self, flags: DirtyFlags) {
        self.dirty = self.dirty.without(flags);
    }
}

impl HostBuilder for RipplesCanvas {
    fn build_descriptor(
        node: &RsxElementNode,
        path: &[u64],
        _context: &BuildCtx,
    ) -> Result<ElementDescriptor, String> {
        let mut hasher = DefaultHasher::new();
        ("RipplesCanvas", path).hash(&mut hasher);
        let mut canvas = Self {
            id: hasher.finish(),
            parent_id: None,
            rings: 0.0,
            arms: 0.0,
            offset: (0.0, 0.0),
            position: (0.0, 0.0),
            size: (0.0, 0.0),
            dirty: DirtyFlags::ALL,
            source_id: GpuPaintSourceId::new(),
            source: None,
            drawn: None,
            revision: 0,
        };
        for (name, value) in node.props.iter() {
            if !canvas.set(name, value.clone()) {
                return Err(format!("unknown prop `{name}` on <RipplesCanvas>"));
            }
        }
        Ok(ElementDescriptor::leaf(Box::new(canvas)))
    }
}

/// The picture and its two numbers to change.
#[component]
pub fn Ripples() -> RsxNode {
    let (theme, _) = use_theme();
    let rings = use_state(|| 5.0_f64);
    let arms = use_state(|| 3.0_f64);
    let canvas = host_builder_node::<RipplesCanvas>("RipplesCanvas")
        .with_prop("rings", rings.get())
        .with_prop("arms", arms.get());
    rsx! {
        <Example>
            <Settings>
                <Amount property="Rings" unit="" min={1.0} max={12.0} binding={rings.binding()} />
                <Amount property="Arms" unit="" min={0.0} max={9.0} binding={arms.binding()} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(240.0),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                {canvas}
            </Element>
        </Example>
    }
}
