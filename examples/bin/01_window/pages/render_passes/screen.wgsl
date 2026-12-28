// The passes that make a picture out of other pictures. Each draws one
// triangle that covers all of its output.

struct Screen {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var linear_clamp: sampler;
@group(0) @binding(1) var first: texture_2d<f32>;
@group(0) @binding(2) var second: texture_2d<f32>;
@group(0) @binding(1) var depths: texture_depth_2d;

@vertex
fn vs_screen(@builtin(vertex_index) index: u32) -> Screen {
    let corner = vec2(f32(index & 1u), f32(index >> 1u)) * 2.0;
    var out: Screen;
    out.position = vec4(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

// Averages what falls onto one pixel of the smaller output, and keeps what is
// bright enough to glow.
@fragment
fn fs_shrink(in: Screen) -> @location(0) vec4<f32> {
    let size = vec2(abs(dpdx(in.uv.x)), abs(dpdy(in.uv.y)));
    var sum = vec3(0.0);
    for (var i = 0; i < 16; i++) {
        let at = (vec2(f32(i % 4), f32(i / 4)) - 1.5) / 4.0;
        let color = textureSampleLevel(first, linear_clamp, in.uv + at * size, 0.0).rgb;
        let brightest = max(color.r, max(color.g, color.b));
        sum += color * smoothstep(0.7, 1.6, brightest);
    }
    return vec4(sum / 16.0, 1.0);
}

fn blur(uv: vec2<f32>, direction: vec2<f32>) -> vec4<f32> {
    let texel = direction / vec2<f32>(textureDimensions(first));
    var sum = vec4(0.0);
    var weights = 0.0;
    for (var i = -14; i <= 14; i++) {
        let weight = exp(-f32(i * i) / 45.0);
        sum += textureSampleLevel(first, linear_clamp, uv + f32(i) * texel, 0.0) * weight;
        weights += weight;
    }
    return sum / weights;
}

@fragment
fn fs_blur_across(in: Screen) -> @location(0) vec4<f32> {
    return blur(in.uv, vec2(1.0, 0.0));
}

@fragment
fn fs_blur_down(in: Screen) -> @location(0) vec4<f32> {
    return blur(in.uv, vec2(0.0, 1.0));
}

// Brings any brightness down to what a display can show. Very bright colors
// turn white, as on film.
fn developed(color: vec3<f32>, position: vec2<f32>) -> vec4<f32> {
    let film = color * (2.51 * color + 0.03) / (color * (2.43 * color + 0.59) + 0.14);
    // A bit of noise hides the steps in dark gradients.
    let noise = fract(52.9829189 * fract(dot(position, vec2(0.06711056, 0.00583715)))) - 0.5;
    return vec4(clamp(film + noise / 400.0 * sqrt(film + 0.002), vec3(0.0), vec3(1.0)), 1.0);
}

@fragment
fn fs_combine(in: Screen) -> @location(0) vec4<f32> {
    let scene = textureSampleLevel(first, linear_clamp, in.uv, 0.0).rgb;
    let glow = textureSampleLevel(second, linear_clamp, in.uv, 0.0).rgb;
    let from_center = in.uv - 0.5;
    let darker = 1.0 - dot(from_center, from_center) * 0.7;
    return developed((scene + glow * 1.1) * darker, in.position.xy);
}

@fragment
fn fs_show_color(in: Screen) -> @location(0) vec4<f32> {
    return developed(textureSampleLevel(first, linear_clamp, in.uv, 0.0).rgb, in.position.xy);
}

// What is close to the light is bright.
@fragment
fn fs_show_depth(in: Screen) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(depths));
    let depth = textureLoad(depths, vec2<i32>(in.uv * size), 0);
    // The field takes up only a part of all depths.
    let is_solid = select(1.0, 0.0, depth == 1.0);
    return vec4(vec3(clamp((0.7 - depth) * 2.6, 0.0, 1.0) * is_solid), 1.0);
}
