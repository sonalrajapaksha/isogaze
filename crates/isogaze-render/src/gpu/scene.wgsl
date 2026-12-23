struct Triangle {
    a: u32,
    b: u32,
    c: u32,
    color: u32,
    normal_x: f32,
    normal_y: f32,
    normal_z: f32,
    flags: u32,
}

struct Line {
    a: u32,
    b: u32,
    color: u32,
    style: u32,
}

struct Point {
    vertex: u32,
    color: u32,
    flags: u32,
}

struct Surface {
    @invariant @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat, either) color: vec4<f32>,
    @location(1) @interpolate(flat, either) normal: vec3<f32>,
    @location(2) @interpolate(flat, either) order: u32,
    @location(3) smooth_normal: vec3<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> positions: array<f32>;
@group(0) @binding(2) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(3) var<storage, read> lines: array<Line>;
@group(0) @binding(4) var<storage, read> points: array<Point>;

@group(0) @binding(5) var<storage, read> corner_normals: array<u32>;

@group(1) @binding(0) var solid_depth: texture_depth_2d;
@group(1) @binding(1) var last_depth: texture_2d<f32>;
@group(1) @binding(2) var last_order: texture_2d<u32>;

const SOLID: u32 = 0u;
const SEE_THROUGH: u32 = 1u;
const ANY: u32 = 2u;
override WANTED: u32 = SOLID;

const CULLED: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);
const LIGHT: vec3<f32> = vec3<f32>(0.450586, 0.350456, 0.821068);
const AMBIENT: f32 = 0.38;

fn sign_of(value: vec2<f32>) -> vec2<f32> {
    return select(vec2<f32>(1.0), vec2<f32>(-1.0), value < vec2<f32>(0.0));
}

fn corner_normal(index: u32) -> vec3<f32> {
    let part = unpack2x16snorm(corner_normals[index]);
    let z = 1.0 - abs(part.x) - abs(part.y);
    return normalize(vec3<f32>(part - max(-z, 0.0) * sign_of(part), z));
}

fn position_of(vertex: u32) -> vec3<f32> {
    let at = vertex * 3u;
    return vec3<f32>(positions[at], positions[at + 1u], positions[at + 2u]);
}

fn to_view(point: vec3<f32>) -> vec3<f32> {
    let relative = point - frame.eye_near.xyz;
    return vec3<f32>(
        dot(relative, frame.right_scale.xyz) * frame.right_scale.w,
        dot(relative, frame.up_scale.xyz) * frame.up_scale.w,
        dot(relative, frame.forward_far.xyz),
    );
}

fn is_perspective() -> bool {
    return frame.flags.z == 0u;
}

fn nearness(depth: f32) -> f32 {
    if is_perspective() {
        return frame.eye_near.w / max(depth, frame.eye_near.w);
    }
    return clamp(1.0 - depth / frame.forward_far.w, 0.0, 1.0);
}

fn to_pixel(view: vec3<f32>) -> vec2<f32> {
    var ndc = view.xy;
    if is_perspective() {
        ndc = ndc / view.z;
    }
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * frame.picture_offset.xy
        + frame.picture_offset.zw;
}

fn from_pixel(pixel: vec2<f32>) -> vec2<f32> {
    let share = pixel / frame.target_line_opacity.xy;
    return vec2<f32>(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0);
}

fn to_clip(view: vec3<f32>) -> vec4<f32> {
    let stretch = frame.picture_offset.xy / frame.target_line_opacity.xy;
    let shift = vec2<f32>(
        stretch.x + 2.0 * frame.picture_offset.z / frame.target_line_opacity.x - 1.0,
        1.0 - stretch.y - 2.0 * frame.picture_offset.w / frame.target_line_opacity.y,
    );
    if is_perspective() {
        return vec4<f32>(view.xy * stretch + shift * view.z, frame.eye_near.w, view.z);
    }
    if view.z <= frame.eye_near.w {
        return vec4<f32>(view.xy * stretch + shift, 2.0, 1.0);
    }
    return vec4<f32>(view.xy * stretch + shift, nearness(view.z), 1.0);
}

fn color_of(packed: u32) -> vec4<f32> {
    let color = unpack4x8unorm(packed);
    return vec4<f32>(color.rgb, color.a * frame.target_line_opacity.w);
}

fn is_wanted(opacity: f32) -> bool {
    if opacity <= 0.0 {
        return false;
    }
    return WANTED == ANY || (WANTED == SOLID) == (opacity >= 1.0);
}

fn hidden() -> Surface {
    var out: Surface;
    out.position = CULLED;
    return out;
}

@vertex
fn triangle_vertex(@builtin(vertex_index) index: u32) -> Surface {
    let order = index / 3u;
    let triangle = triangles[order];
    var out: Surface;
    out.color = color_of(triangle.color);
    if !is_wanted(out.color.a) {
        return hidden();
    }
    out.normal = vec3<f32>(triangle.normal_x, triangle.normal_y, triangle.normal_z);
    out.smooth_normal = out.normal;
    if frame.model.w > 0.0 {
        out.smooth_normal = corner_normal(index);
    }
    let first = position_of(triangle.a);
    if frame.flags.w == 1u && triangle.flags == 1u && WANTED == SOLID {
        var toward = frame.eye_near.xyz - first;
        if !is_perspective() {
            toward = -frame.forward_far.xyz;
        }
        if dot(out.normal, toward) < 0.0 {
            return hidden();
        }
    }
    var point = first;
    switch index % 3u {
        case 1u: { point = position_of(triangle.b); }
        case 2u: { point = position_of(triangle.c); }
        default: {}
    }
    out.position = to_clip(to_view(point));
    out.order = order;
    return out;
}

const QUAD: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
    vec2<f32>(0.0, -1.0),
    vec2<f32>(1.0, -1.0),
    vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, -1.0),
    vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, 1.0),
);

const KIND_LINE: u32 = 2u;
const KIND_GLYPH: u32 = 3u;
const KIND_OVERLAY: u32 = 4u;

@vertex
fn line_vertex(@builtin(vertex_index) index: u32) -> Surface {
    let line_index = index / 6u;
    var corners = QUAD;
    let corner = corners[index % 6u];
    let line = lines[line_index];
    let kind = line.style & 255u;
    if (frame.flags.x & (1u << kind)) == 0u {
        return hidden();
    }
    var out: Surface;
    out.color = color_of(line.color);
    if kind >= KIND_GLYPH {
        out.color.a = 1.0;
    }
    if !is_wanted(out.color.a) {
        return hidden();
    }
    if frame.wire.w > 0.0 && kind < KIND_LINE {
        out.color = vec4<f32>(frame.wire.rgb, out.color.a);
    }
    var a = to_view(position_of(line.a));
    var b = to_view(position_of(line.b));
    let near = frame.eye_near.w;
    if a.z <= near && b.z <= near {
        return hidden();
    }
    if a.z <= near {
        a = mix(a, b, (near * 1.001 - a.z) / (b.z - a.z));
    } else if b.z <= near {
        b = mix(b, a, (near * 1.001 - b.z) / (a.z - b.z));
    }
    let start = to_pixel(a);
    let end = to_pixel(b);
    let delta = end - start;
    let span = max(abs(delta.x), abs(delta.y));
    if frame.lifts.z > 0.0 && kind < KIND_LINE && span < 1.0 && frame.wire.w == 0.0 {
        return hidden();
    }
    var lift = max(abs(a.z - b.z) / max(span, 1.0) * 0.75, frame.lifts.y);
    if kind == KIND_GLYPH {
        lift = 0.02 * frame.lifts.x;
    } else if kind == KIND_OVERLAY {
        lift = 0.03 * frame.lifts.x;
    }
    var along = vec2<f32>(1.0, 0.0);
    if span > 0.0 {
        along = normalize(delta);
    }
    let across = vec2<f32>(-along.y, along.x);
    let width = max(f32((line.style >> 8u) & 255u) / 8.0 * frame.target_line_opacity.z, 1.0);
    let pixel = mix(start, end, corner.x)
        + along * (corner.x - 0.5)
        + across * corner.y * 0.5 * width;
    let depth = mix(nearness(a.z - lift), nearness(b.z - lift), corner.x);
    out.position = vec4<f32>(from_pixel(pixel), depth, 1.0);
    out.order = frame.counts.x + frame.counts.y + line_index;
    return out;
}

@vertex
fn point_vertex(@builtin(vertex_index) index: u32) -> Surface {
    let point_index = index / 6u;
    var corners = QUAD;
    let corner = corners[index % 6u] * vec2<f32>(2.0, 1.0) - vec2<f32>(1.0, 0.0);
    let point = points[point_index];
    if (frame.flags.y == 0u && point.flags == 0u) || (WANTED == ANY && point.flags == 2u) {
        return hidden();
    }
    var out: Surface;
    out.color = color_of(point.color);
    if point.flags == 2u {
        out.color.a = 1.0;
    }
    if !is_wanted(out.color.a) {
        return hidden();
    }
    let view = to_view(position_of(point.vertex));
    if view.z <= frame.eye_near.w {
        return hidden();
    }
    var size = 5.0;
    var lift = 0.0;
    if point.flags == 2u {
        size = 3.0;
        lift = 0.02 * frame.lifts.x;
    }
    let pixel = to_pixel(view) + corner * 0.5 * size * frame.target_line_opacity.z;
    out.position = vec4<f32>(from_pixel(pixel), nearness(view.z - lift), 1.0);
    out.order = frame.counts.x + point_index;
    return out;
}

@vertex
fn axis_vertex(@builtin(vertex_index) index: u32) -> Surface {
    let axis = index / 6u;
    var corners = QUAD;
    let corner = corners[index % 6u];
    let start = frame.axis_points[0].xy;
    let end = frame.axis_points[axis + 1u].xy;
    var along = vec2<f32>(1.0, 0.0);
    if length(end - start) > 0.0 {
        along = normalize(end - start);
    }
    let across = vec2<f32>(-along.y, along.x);
    let pixel = mix(start, end, corner.x) + across * corner.y * 0.5 * max(frame.axis_points[0].z, 1.0);
    var out: Surface;
    out.position = vec4<f32>(from_pixel(pixel), 1.0, 1.0);
    out.color = vec4<f32>(frame.axis_colors[axis].rgb, 1.0);
    return out;
}

fn lit(in: Surface) -> vec4<f32> {
    let light = AMBIENT + (1.0 - AMBIENT) * abs(dot(normalize(in.smooth_normal), LIGHT));
    return vec4<f32>(floor(in.color.rgb * 255.0 * light + 0.001) / 255.0, in.color.a);
}

@fragment
fn solid_triangle(in: Surface) -> @location(0) vec4<f32> {
    return vec4<f32>(lit(in).rgb, 1.0);
}

@fragment
fn depth_only() {}

@fragment
fn solid_plain(in: Surface) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb, 1.0);
}

@fragment
fn picked(in: Surface) -> @location(0) u32 {
    return in.order;
}

struct Peeled {
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
    @location(2) order: u32,
}

fn peel(in: Surface, color: vec4<f32>) -> Peeled {
    let pixel = vec2<i32>(in.position.xy);
    let depth = in.position.z;
    let before = textureLoad(last_depth, pixel, 0).r;
    let is_behind_last = depth < before
        || (depth == before && in.order > textureLoad(last_order, pixel, 0).r);
    if depth <= textureLoad(solid_depth, pixel, 0) || !is_behind_last {
        discard;
    }
    return Peeled(vec4<f32>(color.rgb * color.a, color.a), depth, in.order);
}

@fragment
fn peel_triangle(in: Surface) -> Peeled {
    return peel(in, lit(in));
}

@fragment
fn peel_plain(in: Surface) -> Peeled {
    return peel(in, in.color);
}
