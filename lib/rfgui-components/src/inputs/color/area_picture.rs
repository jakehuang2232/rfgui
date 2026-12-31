//! Draws the areas that mix a hue with black and white, which no gradient of a
//! background does, and the squares behind a color that lets them through.
use super::hsv::{Area, Hsv, on_circle};
use rfgui::ui::{FromPropValue, PropValue, RsxElementNode, RsxNode};
use rfgui::view::base_component::{
    BoxModelSnapshot, DirtyFlags, ElementTrait, EventTarget, LayoutConstraints, LayoutPlacement,
    Layoutable, PaintResourcePreparationContext,
};
use rfgui::view::gpu_paint::{GpuPaintProgram, GpuPaintSource, GpuPaintSourceId};
use rfgui::view::{
    ApplyContext, BuildCtx, ElementDescriptor, HostBuilder, NodeArena, NodeKey, PropApplyOutcome,
    host_builder_node,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

const UNIFORMS: usize = 16;

/// One triangle that is large enough to cover the whole element.
const CORNERS: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];

/// Of the corners of a rectangle.
pub(super) const RECTANGLE_RADIUS: f32 = 6.0;
/// Of the squares, in logical pixels.
const CHECK: f32 = 4.0;

/// Fills its parent with `area` in the middle of it.
pub(super) fn area_picture(hue: f32, area: Area) -> RsxNode {
    let (kind, [width, height], margin) = match area {
        Area::Triangle(triangle) => (TRIANGLE, [triangle.radius; 2], 0.0),
        Area::Rectangle(rectangle) => (RECTANGLE, rectangle.size, rectangle.margin),
    };
    picture(kind)
        .with_prop("hue", f64::from(hue))
        .with_prop("width", f64::from(width))
        .with_prop("height", f64::from(height))
        .with_prop("margin", f64::from(margin))
}

/// Fills its parent with gray and white squares.
pub(super) fn checkerboard() -> RsxNode {
    picture(CHECKERBOARD)
}

fn picture(kind: f64) -> RsxNode {
    host_builder_node::<AreaPicture>("ColorAreaPicture").with_prop("kind", kind)
}

const TRIANGLE: f64 = 0.0;
const RECTANGLE: f64 = 1.0;
const CHECKERBOARD: f64 = 2.0;

fn program() -> Option<Arc<GpuPaintProgram>> {
    static PROGRAM: OnceLock<Option<Arc<GpuPaintProgram>>> = OnceLock::new();
    let build = || {
        let corner = wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        };
        let shader = include_str!("area.wgsl").into();
        GpuPaintProgram::new(shader, 8, wgpu::VertexStepMode::Vertex, Arc::from([corner])).ok()
    };
    PROGRAM.get_or_init(build).clone()
}

fn bytes(values: &[f32]) -> Arc<[u8]> {
    values
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect()
}

struct AreaPicture {
    id: u64,
    parent_id: Option<u64>,
    kind: f32,
    hue: f32,
    /// Of the rectangle, or how far the corners of the triangle are out.
    width: f32,
    height: f32,
    margin: f32,
    offset: (f32, f32),
    position: (f32, f32),
    size: (f32, f32),
    dirty: DirtyFlags,
    source_id: GpuPaintSourceId,
    source: Option<GpuPaintSource>,
    /// The uniforms, extent and scale that `source` was made from.
    drawn: Option<([f32; UNIFORMS], [u32; 2], f32)>,
    revision: u64,
}

impl AreaPicture {
    fn set(&mut self, name: &str, value: PropValue) -> bool {
        let Ok(value) = f64::from_prop_value(value) else {
            return false;
        };
        match name {
            "kind" => self.kind = value as f32,
            "hue" => self.hue = value as f32,
            "width" => self.width = value as f32,
            "height" => self.height = value as f32,
            "margin" => self.margin = value as f32,
            _ => return false,
        }
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
        true
    }

    fn is_visible(&self) -> bool {
        self.size.0 > 0.0 && self.size.1 > 0.0
    }

    fn uniforms(&self, extent: [u32; 2], scale: f32) -> [f32; UNIFORMS] {
        let [r, g, b] = Hsv::full(self.hue).rgb();
        let [x, y] = on_circle(self.hue, 1.0);
        let [width, height] = extent.map(|side| side as f32);
        let shape = [
            self.width,
            self.height,
            self.margin,
            RECTANGLE_RADIUS,
            CHECK,
        ];
        let [area_width, area_height, margin, corner, check] = shape.map(|length| length * scale);
        [
            r,
            g,
            b,
            self.kind,
            x,
            y,
            width,
            height,
            area_width,
            area_height,
            margin,
            corner,
            check,
            0.0,
            0.0,
            0.0,
        ]
    }
}

impl Layoutable for AreaPicture {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }

    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        let Some(program) = program().filter(|_| self.is_visible()) else {
            self.source = None;
            self.drawn = None;
            return;
        };
        let scale = context.device_scale;
        let extent = [self.size.0, self.size.1].map(|side| (side * scale).ceil() as u32);
        let uniforms = self.uniforms(extent, scale);
        if self.drawn == Some((uniforms, extent, scale)) {
            // The engine still has the picture of this revision.
            return;
        }
        self.drawn = Some((uniforms, extent, scale));
        self.revision += 1;
        self.source = GpuPaintSource::new(
            self.source_id,
            self.revision,
            extent,
            scale,
            program,
            bytes(&uniforms),
            bytes(&CORNERS),
            3,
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

impl EventTarget for AreaPicture {}

impl ElementTrait for AreaPicture {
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

impl HostBuilder for AreaPicture {
    fn build_descriptor(
        node: &RsxElementNode,
        path: &[u64],
        _context: &BuildCtx,
    ) -> Result<ElementDescriptor, String> {
        let mut hasher = DefaultHasher::new();
        ("ColorAreaPicture", path).hash(&mut hasher);
        let mut picture = Self {
            id: hasher.finish(),
            parent_id: None,
            kind: 0.0,
            hue: 0.0,
            width: 0.0,
            height: 0.0,
            margin: 0.0,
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
            if !picture.set(name, value.clone()) {
                return Err(format!("unknown prop `{name}` on <ColorAreaPicture>"));
            }
        }
        Ok(ElementDescriptor::leaf(Box::new(picture)))
    }
}
