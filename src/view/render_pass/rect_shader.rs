use super::draw_rect_pass::RectRenderMode;
use super::shader_source::build_shader_source;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum RectBorderKind {
    None,
    Uniform,
    PerSide,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct RectShaderKey {
    pub has_fill: bool,
    pub border: RectBorderKind,
    pub rounded: bool,
    pub opaque: bool,
    pub pass: RectRenderMode,
    pub has_gradient: bool,
    pub has_border_gradient: bool,
}

pub(crate) fn build_rect_shader(device: &wgpu::Device, key: RectShaderKey) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(&format!("Rect Shader {:?}", key)),
        source: wgpu::ShaderSource::Wgsl(rect_shader_source(key).into()),
    })
}

/// The WGSL of one rect shader variant.
fn rect_shader_source(key: RectShaderKey) -> String {
    let read = |file: &str| match file {
        "rect.wgsl" => include_str!("../../shader/rect.wgsl"),
        _ => panic!("unknown shader file {file}"),
    };
    let defined = |name: &str| match name {
        "HAS_FILL" => key.has_fill,
        "BORDER_NONE" => key.border == RectBorderKind::None,
        "BORDER_UNIFORM" => key.border == RectBorderKind::Uniform,
        "ROUNDED" => key.rounded,
        "OPAQUE" => key.opaque,
        "PASS_FILL_ONLY" => key.pass == RectRenderMode::FillOnly,
        "PASS_BORDER_ONLY" => key.pass == RectRenderMode::BorderOnly,
        "HAS_GRADIENT" => key.has_gradient,
        "HAS_BORDER_GRADIENT" => key.has_border_gradient,
        _ => panic!("unknown shader definition {name}"),
    };
    build_shader_source("rect.wgsl", &read, &defined)
}

#[cfg(test)]
mod tests;
