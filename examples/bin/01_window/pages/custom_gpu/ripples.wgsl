// Waves that run outwards from the center and are bent into a spiral.

struct Uniforms {
    // The size of the element, in pixels of the display.
    size: vec2<f32>,
    rings: f32,
    arms: f32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

struct Vertex {
    @builtin(position) clip_position: vec4<f32>,
    // From -1 to 1 along the shorter side of the element.
    @location(0) point: vec2<f32>,
}

@vertex
fn vs_main(@location(0) corner: vec2<f32>) -> Vertex {
    var out: Vertex;
    out.clip_position = vec4(corner, 0.0, 1.0);
    out.point = corner * u.size / min(u.size.x, u.size.y);
    return out;
}

@fragment
fn fs_main(in: Vertex) -> @location(0) vec4<f32> {
    let radius = length(in.point);
    let angle = atan2(in.point.y, in.point.x);
    let wave = 0.5 + 0.5 * sin(radius * u.rings * 6.2832 + angle * u.arms);
    let deep = vec3(0.004, 0.02, 0.07);
    let bright = mix(vec3(0.05, 0.75, 0.62), vec3(0.95, 0.32, 0.12), clamp(radius * 0.6, 0.0, 1.0));
    return vec4(mix(deep, bright, wave * wave), 1.0);
}
