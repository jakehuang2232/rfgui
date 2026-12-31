// Copies a part of a target, smaller and with other colors, and draws such a
// copy into a rounded rectangle. Colors are linear and premultiplied.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;

struct Copy {
    // The first texel of the source to read, how many of them one pixel of the
    // copy covers across, and how far the four samples of it are from its
    // center.
    place: vec4<f32>,
    // How large the picture in the source is, and whether to change colors.
    size: vec4<f32>,
    red: vec4<f32>,
    green: vec4<f32>,
    blue: vec4<f32>,
}
@group(0) @binding(2) var<uniform> copy: Copy;

// Colors that sRGB does not have can be negative or above 1.
fn encode(color: vec3<f32>) -> vec3<f32> {
    let size = abs(color);
    let high = 1.055 * pow(size, vec3<f32>(1.0 / 2.4)) - 0.055;
    return sign(color) * select(high, size * 12.92, size <= vec3<f32>(0.0031308));
}

fn decode(color: vec3<f32>) -> vec3<f32> {
    let size = abs(color);
    let high = pow((size + 0.055) / 1.055, vec3<f32>(2.4));
    return sign(color) * select(high, size / 12.92, size <= vec3<f32>(0.04045));
}

fn change(color: vec4<f32>, red: vec4<f32>, green: vec4<f32>, blue: vec4<f32>) -> vec4<f32> {
    if color.a <= 0.0 {
        return color;
    }
    let encoded = encode(color.rgb / color.a);
    let input = vec4<f32>(encoded, 1.0);
    let changed = vec3<f32>(dot(red, input), dot(green, input), dot(blue, input));
    // Neither darker than black nor brighter than white, unless it was before.
    let least = min(encoded, vec3<f32>(0.0));
    let most = max(encoded, vec3<f32>(1.0));
    return vec4<f32>(decode(clamp(changed, least, most)) * color.a, color.a);
}

@vertex
fn vs_copy(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

// The picture goes on mirrored outside of its edges. The texture can be larger
// than the picture.
fn pick(at: vec2<f32>) -> vec4<f32> {
    let size = copy.size.xy;
    let period = 2.0 * size;
    let wrapped = at - period * floor(at / period);
    let inside = min(wrapped, period - wrapped);
    let texel = clamp(inside, vec2<f32>(0.5), max(size - 0.5, vec2<f32>(0.5)));
    return textureSampleLevel(source, smooth_sampler, texel / vec2<f32>(textureDimensions(source)), 0.0);
}

@fragment
fn fs_copy(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = copy.place.xy + position.xy * copy.place.z;
    let d = copy.place.w;
    var color = pick(at + vec2<f32>(-d, -d));
    if d > 0.0 {
        color += pick(at + vec2<f32>(d, -d));
        color += pick(at + vec2<f32>(-d, d));
        color += pick(at + vec2<f32>(d, d));
        color *= 0.25;
    }
    if copy.size.z > 0.0 {
        color = change(color, copy.red, copy.green, copy.blue);
    }
    return color;
}

struct Shape {
    // What it covers, and the size of the target.
    bounds: vec4<f32>,
    target_size: vec4<f32>,
    // From pixels of the target to where the rectangle is.
    to_local: mat3x3<f32>,
    rect: vec4<f32>,
    radii: vec4<f32>,
    // Where the first texel of the copy is, how many texels a pixel covers
    // across, and whether to change colors.
    texels: vec4<f32>,
    red: vec4<f32>,
    green: vec4<f32>,
    blue: vec4<f32>,
    // From pixels of the target to texels of `above`.
    to_above: mat3x3<f32>,
    // With which `above` comes on top, that times the one inside of it, and
    // whether any of this counts.
    opacity: vec4<f32>,
    // How far the round edge reaches in, how far it bends the picture, how
    // far the colors come apart, and how bright the light on it is.
    glass: vec4<f32>,
    // Towards the light, on the target.
    light: vec4<f32>,
}
@group(0) @binding(2) var<uniform> shape: Shape;
// What comes on top of this, for a group with an opacity.
@group(0) @binding(3) var above: texture_2d<f32>;

@vertex
fn vs_shape(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let at = shape.bounds.xy + corner * shape.bounds.zw;
    let clip = at / shape.target_size.xy * 2.0 - 1.0;
    return vec4<f32>(clip.x, -clip.y, 0.0, 1.0);
}

// A pixel of the target, where the rectangle is.
struct Place {
    at: vec2<f32>,
    // How `at` changes from one pixel to the next.
    right: vec2<f32>,
    below: vec2<f32>,
    is_in_front: bool,
}

fn place_of(position: vec2<f32>) -> Place {
    let point = shape.to_local * vec3<f32>(position, 1.0);
    let at = point.xy / point.z;
    let right = (shape.to_local[0].xy - at * shape.to_local[0].z) / point.z;
    let below = (shape.to_local[1].xy - at * shape.to_local[1].z) / point.z;
    return Place(at, right, below, point.z > 0.0);
}

struct Edge {
    // Negative inside.
    distance: f32,
    // Which way it is to the edge.
    out: vec2<f32>,
}

// The corners are at least as round as `least_radius`.
fn edge_of(at: vec2<f32>, least_radius: f32) -> Edge {
    let half_size = shape.rect.zw * 0.5;
    let from_center = at - shape.rect.xy - half_size;
    let sides = select(shape.radii.xw, shape.radii.yz, from_center.x > 0.0);
    let radius = max(select(sides.x, sides.y, from_center.y > 0.0), least_radius);
    let d = abs(from_center) - half_size + radius;
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    var out = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), d.x > d.y);
    if d.x > 0.0 && d.y > 0.0 {
        out = normalize(d);
    }
    out *= select(vec2<f32>(-1.0), vec2<f32>(1.0), from_center > vec2<f32>(0.0));
    return Edge(distance, out);
}

fn coverage(position: vec2<f32>) -> f32 {
    let place = place_of(position);
    if !place.is_in_front {
        return 0.0;
    }
    let edge = edge_of(place.at, 0.0);
    let per_pixel = length(vec2<f32>(dot(edge.out, place.right), dot(edge.out, place.below)));
    return clamp(0.5 - edge.distance / max(per_pixel, 1.0e-6), 0.0, 1.0);
}

// How much of the picture behind the copy replaces. With an opacity, the copy
// belongs below what comes on top, and fades with it. That is drawn over this
// later, and leaves only a part of what is here.
fn share(position: vec2<f32>) -> f32 {
    let covered = coverage(position);
    if shape.opacity.z <= 0.0 {
        return covered;
    }
    let point = shape.to_above * vec3<f32>(position, 1.0);
    let uv = point.xy / point.z / vec2<f32>(textureDimensions(above));
    let is_inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let alpha = select(0.0, textureSampleLevel(above, smooth_sampler, uv, 0.0).a, is_inside);
    let hidden = shape.opacity.x * alpha;
    let left = max(shape.opacity.y - hidden, 0.0) / max(1.0 - hidden, 1.0e-6);
    return covered * min(left, 1.0);
}

// The copy takes the place of what is there, also where it is transparent: one
// draw removes, and another one adds.
@fragment
fn fs_remove(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, share(position.xy));
}

// What the copy shows at a pixel of the target.
fn behind(position: vec2<f32>) -> vec4<f32> {
    let texel = (position - shape.texels.xy) * shape.texels.z;
    let uv = texel / vec2<f32>(textureDimensions(source));
    let color = textureSampleLevel(source, smooth_sampler, uv, 0.0);
    if shape.texels.w > 0.0 {
        return change(color, shape.red, shape.green, shape.blue);
    }
    return color;
}

// How far aside a ray lands below glass as thick as 1, where its surface is
// inclined by an angle with this sine. That is by the law of refraction.
fn bend(sine: f32) -> f32 {
    let inside = sine / 1.5;
    let cosines = sqrt(1.0 - vec2<f32>(sine, inside) * vec2<f32>(sine, inside));
    let turn = vec2<f32>(
        cosines.x * cosines.y + sine * inside,
        sine * cosines.y - cosines.x * inside,
    );
    return turn.y / turn.x;
}

// What the copy shows aside of a pixel, with the colors apart.
fn bent(position: vec2<f32>, offset: vec2<f32>) -> vec4<f32> {
    let color = behind(position + offset);
    let apart = shape.glass.z;
    if apart <= 0.0 {
        return color;
    }
    let red = behind(position + offset * (1.0 - apart));
    let blue = behind(position + offset * (1.0 + apart));
    return vec4<f32>(red.r, color.g, blue.b, (red.a + color.a + blue.a) / 3.0);
}

// How much an edge that faces this way on the target reflects of the light.
// The side away from it catches some from within.
fn lit(out: vec2<f32>) -> f32 {
    let facing = dot(out, shape.light.xy) / max(length(out), 1.0e-6);
    return facing * facing * select(0.6, 1.0, facing > 0.0);
}

fn through_glass(position: vec2<f32>) -> vec4<f32> {
    let place = place_of(position);
    let depth = shape.glass.x;
    // Where the edge is wider than a corner is round, the normals would jump
    // from one side to the other.
    let lens = edge_of(place.at, depth);
    let lens_out = vec2<f32>(dot(lens.out, place.right), dot(lens.out, place.below));
    let half_pixel = 0.5 * length(lens_out) / depth;
    // The edge is a quarter of a circle.
    let sine = 1.0 + lens.distance / depth;
    if sine + half_pixel <= 0.0 || !place.is_in_front {
        return behind(position);
    }
    // How far aside it is on the target for a bend of 1.
    let area = place.right.x * place.below.y - place.right.y * place.below.x;
    let inward = -lens.out * shape.glass.y;
    let aside = vec2<f32>(
        inward.x * place.below.y - inward.y * place.below.x,
        inward.y * place.right.x - inward.x * place.right.y,
    ) / select(area, 1.0e12, abs(area) < 1.0e-12);
    // Close to the rim, one pixel shows a long stretch of the picture.
    let ends = clamp(vec2<f32>(sine - half_pixel, sine + half_pixel), vec2<f32>(0.0), vec2<f32>(1.0));
    let stretch = (bend(ends.y) - bend(ends.x)) * length(aside);
    let count = clamp(ceil(stretch * 0.5), 1.0, 8.0);
    var color = vec4<f32>(0.0);
    for (var index = 0.5; index < count; index += 1.0) {
        color += bent(position, aside * bend(mix(ends.x, ends.y, index / count)));
    }
    color /= count;
    if shape.glass.w > 0.0 {
        let edge = edge_of(place.at, 0.0);
        let out = vec2<f32>(dot(edge.out, place.right), dot(edge.out, place.below));
        let line = lit(out) * smoothstep(1.5, 0.5, -edge.distance);
        let glow = 0.35 * lit(lens_out) * pow(clamp(sine, 0.0, 1.0), 4.0);
        let light = clamp(shape.glass.w * (line + glow), 0.0, 1.0);
        color = color * (1.0 - light) + vec4<f32>(light);
    }
    return color;
}

@fragment
fn fs_add(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    if shape.glass.x > 0.0 {
        return through_glass(position.xy) * share(position.xy);
    }
    return behind(position.xy) * share(position.xy);
}
