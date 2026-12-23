struct Grid {
    origin_spacing: vec4<f32>,
    size: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> grid: Grid;
@group(0) @binding(2) var samples: texture_3d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;
@group(0) @binding(4) var colors: texture_2d<f32>;

@group(1) @binding(0) var solid_depth: texture_depth_2d;
@group(1) @binding(1) var from_depth: texture_2d<f32>;
@group(1) @binding(2) var to_depth: texture_2d<f32>;

override TO_LAYER: bool = true;

const LEAST_COVER: f32 = 0.01;
const FULL: f32 = 0.995;
const MOST_STEPS: u32 = 2048u;
const ENDLESS: f32 = 1e30;

@vertex
fn whole_screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn distance_of(nearness: f32) -> f32 {
    if nearness <= 0.0 {
        return ENDLESS;
    }
    if frame.flags.z == 0u {
        return max(frame.eye_near.w / nearness, frame.eye_near.w);
    }
    return max((1.0 - nearness) * frame.forward_far.w, frame.eye_near.w);
}

fn color_at(position: f32) -> vec4<f32> {
    let steps = f32(textureDimensions(colors).x - 1u);
    let at = clamp(position, 0.0, 1.0) * steps;
    let first = min(floor(at), steps - 1.0);
    let low = textureLoad(colors, vec2<i32>(i32(first), 0), 0);
    let high = textureLoad(colors, vec2<i32>(i32(first) + 1, 0), 0);
    return mix(low, high, at - first);
}

@fragment
fn march(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let start = textureLoad(from_depth, pixel, 0).r;
    if start < 0.0 {
        discard;
    }
    var limit = distance_of(textureLoad(solid_depth, pixel, 0));
    if TO_LAYER {
        limit = min(limit, distance_of(textureLoad(to_depth, pixel, 0).r));
    }
    let share = (position.xy - frame.picture_offset.zw) / frame.picture_offset.xy;
    let ndc = vec2<f32>(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0);
    let sideways = frame.right_scale.xyz * ndc.x / frame.right_scale.w
        + frame.up_scale.xyz * ndc.y / frame.up_scale.w;
    var eye = frame.eye_near.xyz;
    var direction = frame.forward_far.xyz;
    if frame.flags.z == 0u {
        direction += sideways;
    } else {
        eye += sideways;
    }
    let spacing = grid.origin_spacing.w;
    let low = grid.origin_spacing.xyz - spacing;
    let high = grid.origin_spacing.xyz + grid.size.xyz * spacing;
    var enter = distance_of(start);
    for (var axis = 0u; axis < 3u; axis++) {
        if direction[axis] == 0.0 {
            if eye[axis] < low[axis] || eye[axis] > high[axis] {
                discard;
            }
            continue;
        }
        let a = (low[axis] - eye[axis]) / direction[axis];
        let b = (high[axis] - eye[axis]) / direction[axis];
        enter = max(enter, min(a, b));
        limit = min(limit, max(a, b));
    }
    let step = spacing * frame.march.x;
    let along = step / length(direction);
    let first = ceil(enter / along - frame.march.y);
    var front = vec4<f32>(0.0);
    for (var index = 0u; index < MOST_STEPS; index++) {
        let distance = (first + f32(index) + frame.march.y) * along;
        if distance >= limit || front.a >= FULL {
            break;
        }
        let at = (eye + distance * direction - grid.origin_spacing.xyz) / spacing;
        let sample = textureSampleLevel(samples, smooth_sampler, (at + 1.5) / (grid.size.xyz + 2.0), 0.0).rg;
        if sample.g < LEAST_COVER {
            continue;
        }
        let color = color_at(sample.r / sample.g);
        let opacity = 1.0 - exp(-color.a * sample.g * step);
        front += (1.0 - front.a) * opacity * vec4<f32>(color.rgb, 1.0);
    }
    return front;
}
