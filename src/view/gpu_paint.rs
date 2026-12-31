//! Immutable, engine-scheduled GPU paint. A source owns only its declared
//! offscreen output. Scene clips, transforms and effects belong to the scene.
//! It is drawn by a single call, with one triangle list, one vertex stream and
//! one uniform block, or by render passes of its author, which declare what
//! they depend on; see [`GpuPaintPasses`].
use std::collections::hash_map::Entry;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use passes::AnyPasses;
pub use passes::{GpuPaintGraph, GpuPaintPasses, GpuPaintTexture};

const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const EXTENDED_OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Process-unique source namespace, independent of any consumer's node ID.
/// Copy this identity when multiple paint owners sample the same producer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GpuPaintSourceId(u64);
impl Default for GpuPaintSourceId {
    fn default() -> Self {
        Self::new()
    }
}
impl GpuPaintSourceId {
    pub fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT
            .try_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |n| n.checked_add(1),
            )
            .expect("GPU paint source identity exhausted");
        Self(id)
    }
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPaintProgram {
    pub(crate) shader: Arc<str>,
    pub(crate) stride: u64,
    pub(crate) step: wgpu::VertexStepMode,
    pub(crate) attributes: Arc<[wgpu::VertexAttribute]>,
    pub(crate) uniform_size: u64,
}

impl GpuPaintProgram {
    /// Validate the complete shader and its resource interface without a GPU.
    /// The fragment output is premultiplied linear RGBA; the engine supplies
    /// the sRGB target conversion and premultiplied blending.
    pub fn new(
        shader: Arc<str>,
        stride: u64,
        step: wgpu::VertexStepMode,
        attributes: Arc<[wgpu::VertexAttribute]>,
    ) -> Result<Arc<Self>, String> {
        let module =
            naga::front::wgsl::parse_str(&shader).map_err(|e| e.emit_to_string(&shader))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|e| e.to_string())?;
        if stride == 0 || stride > 2048 || stride % 4 != 0 || attributes.len() > 16 {
            return Err("unsupported GPU paint vertex layout".into());
        }
        let mut locations = std::collections::BTreeSet::new();
        for a in attributes.iter() {
            if a.shader_location >= 16
                || !locations.insert(a.shader_location)
                || a.offset % 4 != 0
                || a.offset
                    .checked_add(a.format.size())
                    .is_none_or(|end| end > stride)
                || !matches!(
                    a.format,
                    wgpu::VertexFormat::Float32
                        | wgpu::VertexFormat::Float32x2
                        | wgpu::VertexFormat::Float32x3
                        | wgpu::VertexFormat::Float32x4
                )
            {
                return Err("unsupported GPU paint attribute".into());
            }
        }
        let mut uniform_size = None;
        for (_, global) in module.global_variables.iter() {
            if let Some(binding) = &global.binding {
                if binding.group != 0
                    || binding.binding != 0
                    || global.space != naga::AddressSpace::Uniform
                    || uniform_size.is_some()
                {
                    return Err("GPU paint only permits uniform group 0 binding 0".into());
                }
                let naga::TypeInner::Struct { span, .. } = module.types[global.ty].inner else {
                    return Err("GPU paint uniform must be a struct".into());
                };
                uniform_size = Some(u64::from(span));
            } else if !matches!(global.space, naga::AddressSpace::Private) {
                return Err("undeclared GPU paint resource".into());
            }
        }
        let uniform_size = uniform_size.ok_or("GPU paint requires one uniform block")?;
        if uniform_size == 0 || uniform_size > 65536 {
            return Err("GPU paint uniform exceeds portable limits".into());
        }
        let vertex = module
            .entry_points
            .iter()
            .find(|e| e.name == "vs_main" && e.stage == naga::ShaderStage::Vertex)
            .ok_or("missing vs_main")?;
        if module.entry_points.len() != 2
            || !module
                .entry_points
                .iter()
                .any(|e| e.name == "fs_main" && e.stage == naga::ShaderStage::Fragment)
        {
            return Err("GPU paint requires exactly vs_main and fs_main".into());
        }
        let mut input_locations = std::collections::BTreeSet::new();
        fn check_input(
            module: &naga::Module,
            ty: naga::Handle<naga::Type>,
            binding: &Option<naga::Binding>,
            attrs: &[wgpu::VertexAttribute],
            seen: &mut std::collections::BTreeSet<u32>,
        ) -> Result<(), String> {
            if let Some(naga::Binding::Location { location, .. }) = binding {
                let size = match module.types[ty].inner {
                    naga::TypeInner::Scalar(naga::Scalar {
                        kind: naga::ScalarKind::Float,
                        width: 4,
                    }) => 4,
                    naga::TypeInner::Vector {
                        size,
                        scalar:
                            naga::Scalar {
                                kind: naga::ScalarKind::Float,
                                width: 4,
                            },
                    } => size as u64 * 4,
                    _ => return Err("GPU paint vertex input must be float32".into()),
                };
                if !seen.insert(*location)
                    || !attrs
                        .iter()
                        .any(|a| a.shader_location == *location && a.format.size() == size)
                {
                    return Err("GPU paint shader/layout mismatch".into());
                }
            } else if binding.is_none() {
                let naga::TypeInner::Struct { ref members, .. } = module.types[ty].inner else {
                    return Err("unbound vertex input".into());
                };
                for m in members {
                    check_input(module, m.ty, &m.binding, attrs, seen)?;
                }
            }
            Ok(())
        }
        for arg in &vertex.function.arguments {
            check_input(
                &module,
                arg.ty,
                &arg.binding,
                &attributes,
                &mut input_locations,
            )?;
        }
        if input_locations != locations {
            return Err("unused GPU paint vertex attributes".into());
        }
        interface::validate(&module)?;
        Ok(Arc::new(Self {
            shader,
            stride,
            step,
            attributes,
            uniform_size,
        }))
    }
}

/// Work actually encoded for a source in the most recently completed frame.
/// None in an observation means a valid enclosing raster avoided reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuPaintWork {
    Rendered,
    Reused,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPaintObservation {
    pub id: GpuPaintSourceId,
    pub revision: u64,
    pub extent: [u32; 2],
    pub work: Option<GpuPaintWork>,
    pub valid_resident: bool,
}

/// Frozen input for one GPU paint output.
///
/// `revision` is the change signal, managed by the caller: the same
/// (id, revision) must describe the same picture. The engine
/// trusts it and never compares payload bytes, so a caller that changes the
/// payload without bumping the revision keeps seeing the old picture until
/// the next bump. Equality compares the id, the revision and the fixed-size
/// facts (extent, scale, output format, program, draw counts, the type of the
/// passes), so a texture of the wrong size is never reused.
///
/// Several nodes may hold sources with the same id. In one frame every
/// consumer of an id shows a single source: the one with the highest
/// revision, and among equal revisions that still differ, the first in
/// paint order.
///
/// Cloning keeps immutable input alive until graph work finishes; no user
/// callback can mutate it during recording or execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPaintSource {
    pub(crate) id: GpuPaintSourceId,
    pub(crate) revision: u64,
    pub(crate) extent: [u32; 2],
    pub(crate) scale_bits: u32,
    pub(crate) output_format: wgpu::TextureFormat,
    pub(crate) content: Content,
}

/// How a source is drawn.
#[derive(Clone)]
pub(crate) enum Content {
    Draw(DrawCall),
    Passes(Arc<dyn AnyPasses>),
}

#[derive(Clone, Debug)]
pub(crate) struct DrawCall {
    pub(crate) program: Arc<GpuPaintProgram>,
    pub(crate) uniforms: Arc<[u8]>,
    pub(crate) vertices: Arc<[u8]>,
    pub(crate) vertex_count: u32,
    pub(crate) instance_count: u32,
}

impl PartialEq for Content {
    /// Leaves out what the revision stands for.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            // Payload lengths are fixed by the program and the draw counts.
            (Self::Draw(this), Self::Draw(other)) => {
                this.vertex_count == other.vertex_count
                    && this.instance_count == other.instance_count
                    && this.program == other.program
            }
            (Self::Passes(this), Self::Passes(other)) => this.passes_type() == other.passes_type(),
            _ => false,
        }
    }
}
impl Eq for Content {}

impl std::fmt::Debug for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Draw(draw) => draw.fmt(f),
            Self::Passes(_) => f.write_str("Passes"),
        }
    }
}

impl GpuPaintSource {
    /// Freeze a source. `revision` must change whenever `uniforms` or
    /// `vertices` change; see [`GpuPaintSource`] for what happens when the
    /// same (id, revision) is reused for different content.
    pub fn new(
        id: GpuPaintSourceId,
        revision: u64,
        extent: [u32; 2],
        scale: f32,
        program: Arc<GpuPaintProgram>,
        uniforms: Arc<[u8]>,
        vertices: Arc<[u8]>,
        vertex_count: u32,
        instance_count: u32,
    ) -> Result<Self, &'static str> {
        let count = match program.step {
            wgpu::VertexStepMode::Vertex => vertex_count,
            wgpu::VertexStepMode::Instance => instance_count,
        };
        if uniforms.len() as u64 != program.uniform_size
            || vertex_count % 3 != 0
            || vertex_count > 1_000_000
            || instance_count > 1_000_000
            || program.stride.checked_mul(u64::from(count)) != Some(vertices.len() as u64)
            || vertices.len() > 64 * 1024 * 1024
        {
            return Err("invalid frozen GPU paint source");
        }
        let draw = DrawCall {
            program,
            uniforms,
            vertices,
            vertex_count,
            instance_count,
        };
        Self::with_content(id, revision, extent, scale, Content::Draw(draw))
    }

    /// Freeze a source that render passes of your own draw. `revision` must
    /// change whenever `passes` would draw a different picture.
    pub fn from_passes(
        id: GpuPaintSourceId,
        revision: u64,
        extent: [u32; 2],
        scale: f32,
        passes: impl GpuPaintPasses,
    ) -> Result<Self, &'static str> {
        let passes = Content::Passes(Arc::new(passes));
        Self::with_content(id, revision, extent, scale, passes)
    }

    fn with_content(
        id: GpuPaintSourceId,
        revision: u64,
        extent: [u32; 2],
        scale: f32,
        content: Content,
    ) -> Result<Self, &'static str> {
        if revision == 0 || extent.contains(&0) || !scale.is_finite() || scale <= 0.0 {
            return Err("invalid frozen GPU paint source");
        }
        Ok(Self {
            id,
            revision,
            extent,
            scale_bits: scale.to_bits(),
            output_format: OUTPUT_FORMAT,
            content,
        })
    }
    /// Draws the picture with 16 bits a channel, for colors that sRGB does not
    /// have: channels below 0 or above 1, in linear sRGB. On a screen that
    /// supports HDR, a window that shows the source then puts out 16-bit color.
    /// It takes twice the memory.
    pub fn with_extended_output(mut self) -> Self {
        self.output_format = EXTENDED_OUTPUT_FORMAT;
        self
    }
    /// The format of the texture that the source is drawn into.
    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }
    /// Whether the picture can have colors that sRGB does not have.
    pub(crate) fn exceeds_srgb(&self) -> bool {
        self.output_format == EXTENDED_OUTPUT_FORMAT
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Whether `self` should replace `current` as the frame's source for
    /// their shared id: a higher revision wins, and an earlier source keeps
    /// its place on a tie.
    pub(crate) fn supersedes(&self, current: &Self) -> bool {
        self.revision > current.revision
    }
    pub fn extent(&self) -> [u32; 2] {
        self.extent
    }
    /// The size of the texture the source renders into: its extent, scaled
    /// down as a whole when a side exceeds the device's texture limit. The
    /// producer draws in clip space, so a smaller target holds the same
    /// picture at a lower resolution, stretched back over its bounds when
    /// composited.
    pub(crate) fn resident_extent(&self, max_dimension: u32) -> [u32; 2] {
        let longest = self.extent[0].max(self.extent[1]);
        if longest <= max_dimension {
            return self.extent;
        }
        let fit = f64::from(max_dimension) / f64::from(longest);
        self.extent
            .map(|n| ((f64::from(n) * fit) as u32).clamp(1, max_dimension))
    }
    pub(crate) fn allocated_bytes(&self, max_dimension: u32) -> u64 {
        let [width, height] = self.resident_extent(max_dimension);
        let payload = match &self.content {
            Content::Draw(draw) => draw.uniforms.len() + draw.vertices.len(),
            Content::Passes(_) => 0,
        };
        let texel = if self.exceeds_srgb() { 8 } else { 4 };
        u64::from(width) * u64::from(height) * texel + payload as u64
    }
    pub(crate) fn matches_size(&self, size: [f32; 2]) -> bool {
        size.into_iter()
            .zip(self.extent)
            .all(|(logical, physical)| {
                logical.is_finite()
                    && logical > 0.0
                    && (logical * f32::from_bits(self.scale_bits)).ceil() == physical as f32
            })
    }
    pub(crate) fn key(&self) -> crate::view::frame_graph::PersistentTextureKey {
        crate::view::frame_graph::PersistentTextureKey::GpuSource(self.id.get())
    }
    pub(crate) fn descriptor(
        &self,
        max_dimension: u32,
    ) -> crate::view::frame_graph::texture_resource::TextureDesc {
        let [width, height] = self.resident_extent(max_dimension);
        crate::view::frame_graph::texture_resource::TextureDesc::new(
            width,
            height,
            self.output_format,
            wgpu::TextureDimension::D2,
        )
        .with_label("GPU Paint Source")
    }
}

/// The sources a frame draws, one for each id. Commands that share an id may
/// disagree on its source; budget, texture and cache entry all use this one.
#[derive(Clone, Debug, Default)]
pub(crate) struct GpuPaintPlan {
    pub(crate) sources: FxHashMap<u64, GpuPaintSource>,
    /// Drawn every frame, into a texture that is not kept.
    pub(crate) transient: FxHashSet<u64>,
}

impl GpuPaintPlan {
    /// `claim_budget` is asked once per id, in the order the ids first
    /// appear, whether the cache has room for that many bytes.
    pub(crate) fn new<'a>(
        used: impl IntoIterator<Item = &'a GpuPaintSource>,
        max_texture_dimension: u32,
        mut claim_budget: impl FnMut(u64) -> bool,
    ) -> Self {
        let mut plan = Self::default();
        let mut order = Vec::new();
        for source in used {
            match plan.sources.entry(source.id.get()) {
                Entry::Vacant(entry) => {
                    order.push(source.id.get());
                    entry.insert(source.clone());
                }
                Entry::Occupied(mut entry) => {
                    if source.supersedes(entry.get()) {
                        entry.insert(source.clone());
                    }
                }
            }
        }
        for id in order {
            if !claim_budget(plan.sources[&id].allocated_bytes(max_texture_dimension)) {
                plan.transient.insert(id);
            }
        }
        plan
    }
}

mod interface;
pub(crate) mod passes;
pub(crate) mod render;
#[cfg(test)]
mod tests;
