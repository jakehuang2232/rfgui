// Draws the solids: into the shadow map, upside down for the reflection, and
// into the picture. All colors are linear, and may be brighter than 1.

struct Surroundings {
    camera: mat4x4<f32>,
    light: mat4x4<f32>,
    eye: vec3<f32>,
    height_sign: f32,
    to_light: vec3<f32>,
    ball: vec4<f32>,
}

@group(0) @binding(0) var<uniform> around: Surroundings;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var reflection: texture_2d<f32>;
@group(0) @binding(4) var linear_clamp: sampler;

struct Corner {
    // The corner of the box it belongs to, -1 or 1 along each axis, and the
    // way to go from there by the radius of the edges.
    @location(0) corner: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct Solid {
    @location(2) center: vec3<f32>,
    @location(3) radius: f32,
    @location(4) half_size: vec3<f32>,
    @location(5) glow: f32,
    @location(6) turn: vec3<f32>,
    @location(7) color: vec3<f32>,
}

struct Point {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
    @location(3) @interpolate(flat) glow: f32,
}

fn turned(by: vec3<f32>, point: vec3<f32>) -> vec3<f32> {
    let s = sin(by);
    let c = cos(by);
    var p = point;
    p = vec3(p.x, c.x * p.y - s.x * p.z, s.x * p.y + c.x * p.z);
    p = vec3(c.y * p.x + s.y * p.z, p.y, c.y * p.z - s.y * p.x);
    return vec3(c.z * p.x - s.z * p.y, s.z * p.x + c.z * p.y, p.z);
}

fn place_of(at: Corner, solid: Solid) -> vec3<f32> {
    let local = at.corner * (solid.half_size - solid.radius) + at.normal * solid.radius;
    return solid.center + turned(solid.turn, local);
}

@vertex
fn vs_shadow(at: Corner, solid: Solid) -> @builtin(position) vec4<f32> {
    return around.light * vec4(place_of(at, solid), 1.0);
}

@vertex
fn vs_solid(at: Corner, solid: Solid) -> Point {
    var out: Point;
    out.world = place_of(at, solid);
    out.normal = turned(solid.turn, at.normal);
    let seen = vec3(out.world.x, out.world.y * around.height_sign, out.world.z);
    out.position = around.camera * vec4(seen, 1.0);
    out.color = solid.color;
    out.glow = solid.glow;
    return out;
}

// How much of the light reaches a point, from 0 to 1.
fn lit(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    let at = around.light * vec4(world + normal * 1.5, 1.0);
    let uv = at.xy * vec2(0.5, -0.5) + 0.5;
    let texel = 1.4 / vec2<f32>(textureDimensions(shadow_map));
    var sum = 0.0;
    for (var i = 0; i < 9; i++) {
        let offset = vec2(f32(i % 3), f32(i / 3)) - 1.0;
        sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset * texel, at.z - 0.001);
    }
    let is_outside = any(abs(at.xy) > vec2(1.0));
    return select(sum / 9.0, 1.0, is_outside);
}

// What a shiny surface shows of a room that is not there: a dark blue sky with
// a long soft lamp.
fn room(way: vec3<f32>) -> vec3<f32> {
    let sky = mix(vec3(0.01, 0.01, 0.03), vec3(0.1, 0.14, 0.3), smoothstep(-0.2, 1.0, way.y));
    let lamp = smoothstep(0.1, 0.02, abs(way.z + 0.35)) * smoothstep(0.3, 0.7, way.y);
    return sky + lamp * vec3(0.7, 0.75, 0.9);
}

struct Falling {
    diffuse: vec3<f32>,
    shiny: vec3<f32>,
}

fn light_at(world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>) -> Falling {
    var out: Falling;
    let sun = vec3(0.95, 0.9, 0.82) * lit(world, normal);
    let half_way = normalize(around.to_light + to_eye);
    out.diffuse = sun * max(dot(normal, around.to_light), 0.0);
    out.shiny = sun * pow(max(dot(normal, half_way), 0.0), 90.0) * 0.6;

    let to_ball = around.ball.xyz - world;
    let distance_squared = dot(to_ball, to_ball);
    let shine = vec3(0.45, 0.85, 1.0) * around.ball.w * 2.6 / (1.0 + distance_squared * 0.0011);
    let ball_way = to_ball / sqrt(distance_squared + 0.001);
    // Also wraps a little around what faces away.
    out.diffuse += shine * max(dot(normal, ball_way) * 0.8 + 0.2, 0.0);
    out.shiny += shine * pow(max(dot(normal, normalize(ball_way + to_eye)), 0.0), 60.0);

    out.diffuse += mix(vec3(0.05, 0.05, 0.09), vec3(0.13, 0.15, 0.24), normal.y * 0.5 + 0.5);
    return out;
}

@fragment
fn fs_solid(in: Point) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);
    let to_eye = normalize(around.eye - in.world);
    let falling = light_at(in.world, normal, to_eye);
    let grazing = pow(1.0 - max(dot(normal, to_eye), 0.0), 5.0);
    let mirrored = room(reflect(-to_eye, normal)) * mix(0.05, 0.6, grazing);
    let color = in.color * (falling.diffuse + in.glow) + falling.shiny * 0.5 + mirrored;
    return vec4(color, 1.0);
}

// The lines of a grid with cells of `size`, equally wide however far away.
fn grid(at: vec2<f32>, size: f32) -> f32 {
    let cell = at / size;
    let width = fwidth(cell) * 0.9;
    let away = abs(fract(cell - 0.5) - 0.5);
    let line = 1.0 - smoothstep(vec2(0.0), width * 1.5, away);
    return max(line.x, line.y);
}

@fragment
fn fs_floor(in: Point) -> @location(0) vec4<f32> {
    let to_eye = normalize(around.eye - in.world);
    let up = vec3(0.0, 1.0, 0.0);
    let falling = light_at(in.world, up, to_eye);
    let near_ball = exp(-distance(in.world, around.ball.xyz) * 0.014) * around.ball.w;
    let is_field = step(abs(in.world.x), 330.0) * step(abs(in.world.z), 200.0);
    let line = grid(in.world.xz + vec2(330.0, 200.0), 40.0);
    let lines = line * is_field * (vec3(0.03, 0.03, 0.11) + vec3(0.05, 0.4, 0.6) * near_ball);

    // The floor is a little rough, so what it mirrors is not quite sharp.
    let size = vec2<f32>(textureDimensions(reflection));
    let uv = in.position.xy / (size * 2.0);
    var mirrored = vec3(0.0);
    for (var i = 0; i < 16; i++) {
        let turn = f32(i) * 2.4;
        let offset = vec2(cos(turn), sin(turn)) * sqrt(f32(i) + 0.5) * 0.7;
        mirrored += textureSampleLevel(reflection, linear_clamp, uv + offset / size, 0.0).rgb;
    }
    let grazing = pow(1.0 - max(to_eye.y, 0.0), 3.0);
    let color = in.color * falling.diffuse + falling.shiny * 0.05 + lines
        + mirrored / 16.0 * mix(0.22, 0.8, grazing);
    let fade = smoothstep(900.0, 250.0, length(in.world.xz));
    return vec4(color * fade, 1.0);
}
