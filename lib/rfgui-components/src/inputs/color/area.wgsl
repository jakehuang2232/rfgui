// The areas of the color components that mix a hue with black and white, and
// the squares behind a color that lets them through.

struct Uniforms {
    // The full color of the hue, encoded as sRGB, and which of the pictures.
    full: vec4<f32>,
    // Which way the corner of the triangle with the full color points.
    direction: vec2<f32>,
    // In pixels, as is what follows.
    size: vec2<f32>,
    // Of the rectangle, or how far the corners of the triangle are out.
    area: vec2<f32>,
    margin: f32,
    corner: f32,
    check: f32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    // From the center, in pixels, with y down.
    @location(0) at: vec2<f32>,
}

@vertex
fn vs_main(@location(0) corner: vec2<f32>) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(corner, 0.0, 1.0);
    out.at = vec2<f32>(corner.x, -corner.y) * u.size * 0.5;
    return out;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn triangle(at: vec2<f32>) -> vec4<f32> {
    // A third of a turn clockwise, and one the other way.
    let half_root = 0.8660254;
    let d = u.direction;
    let black = vec2<f32>(-0.5 * d.x - half_root * d.y, half_root * d.x - 0.5 * d.y);
    let white = -d - black;
    // How much of each corner is here.
    let along = vec3<f32>(dot(at, d), dot(at, black), dot(at, white));
    let weights = (1.0 + 2.0 * along / u.area.x) / 3.0;
    let edge = min(weights.x, min(weights.y, weights.z)) * 1.5 * u.area.x;
    let inside = max(weights, vec3<f32>(0.0));
    let share = inside / (inside.x + inside.y + inside.z);
    return vec4<f32>(u.full.rgb * share.x + share.z, clamp(edge + 0.5, 0.0, 1.0));
}

fn rectangle(at: vec2<f32>) -> vec4<f32> {
    let share = clamp(at / (u.area - 2.0 * u.margin) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let color = mix(vec3<f32>(1.0), u.full.rgb, share.x) * (1.0 - share.y);
    let past = abs(at) - u.area * 0.5 + u.corner;
    let edge = u.corner - length(max(past, vec2<f32>(0.0))) - min(max(past.x, past.y), 0.0);
    return vec4<f32>(color, clamp(edge + 0.5, 0.0, 1.0));
}

fn checkerboard(at: vec2<f32>) -> vec4<f32> {
    let square = floor((at + u.size * 0.5) / u.check);
    let odd = abs(square.x + square.y) % 2.0;
    return vec4<f32>(vec3<f32>(mix(1.0, 0.8, odd)), 1.0);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    var color: vec4<f32>;
    if u.full.w < 0.5 {
        color = triangle(in.at);
    } else if u.full.w < 1.5 {
        color = rectangle(in.at);
    } else {
        color = checkerboard(in.at);
    }
    return vec4<f32>(to_linear(color.rgb) * color.a, color.a);
}
