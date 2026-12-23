@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> light: Frame;
@group(1) @binding(0) var solid_depth: texture_depth_2d;
@group(1) @binding(1) var shadow_depth: texture_depth_2d;

const LIGHT: vec3<f32> = vec3<f32>(0.450586, 0.350456, 0.821068);
const AMBIENT: f32 = 0.38;
const REACH: f32 = 0.5;
const TAPS: u32 = 8u;
const TURN: f32 = 6.2831853;

@vertex
fn whole_screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn is_perspective() -> bool {
    return frame.flags.z == 0u;
}

fn distance_of(nearness: f32) -> f32 {
    if is_perspective() {
        return frame.eye_near.w / nearness;
    }
    return (1.0 - nearness) * frame.forward_far.w;
}

fn depth_at(pixel: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(solid_depth));
    return textureLoad(solid_depth, clamp(pixel, vec2<i32>(0), size - 1), 0);
}

fn position_at(pixel: vec2<i32>, nearness: f32) -> vec3<f32> {
    let share = (vec2<f32>(pixel) + 0.5 - frame.picture_offset.zw) / frame.picture_offset.xy;
    let ndc = vec2<f32>(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0);
    let sideways = frame.right_scale.xyz * ndc.x / frame.right_scale.w
        + frame.up_scale.xyz * ndc.y / frame.up_scale.w;
    let distance = distance_of(nearness);
    if is_perspective() {
        return frame.eye_near.xyz + distance * (frame.forward_far.xyz + sideways);
    }
    return frame.eye_near.xyz + sideways + distance * frame.forward_far.xyz;
}

fn slope(pixel: vec2<i32>, step: vec2<i32>, here: vec3<f32>, nearness: f32) -> vec3<f32> {
    let before = depth_at(pixel - step);
    let after = depth_at(pixel + step);
    if after > 0.0 && (before <= 0.0 || abs(after - nearness) < abs(before - nearness)) {
        return position_at(pixel + step, after) - here;
    }
    if before > 0.0 {
        return here - position_at(pixel - step, before);
    }
    return vec3<f32>(0.0);
}

fn random(pixel: vec2<u32>, index: u32) -> vec3<f32> {
    var hash = pixel.x * 0x9e3779b9u ^ (pixel.y * 0x85ebca6bu);
    hash = (hash ^ (hash >> 15u)) * 0xc2b2ae35u;
    let shift = vec3<f32>(
        f32(hash & 1023u),
        f32((hash >> 10u) & 1023u),
        f32((hash >> 20u) & 1023u),
    ) / 1024.0;
    return fract(shift + f32(index + 1u) * vec3<f32>(0.8191725, 0.6710436, 0.5497005));
}

fn openness(pixel: vec2<i32>, here: vec3<f32>, normal: vec3<f32>) -> f32 {
    var other = vec3<f32>(0.0, 0.0, 1.0);
    if abs(normal.z) > 0.9 {
        other = vec3<f32>(1.0, 0.0, 0.0);
    }
    let right = normalize(cross(normal, other));
    let up = cross(right, normal);
    let reach = REACH * frame.model.x;
    var hidden = 0.0;
    for (var tap = 0u; tap < TAPS; tap++) {
        let share = random(vec2<u32>(pixel), u32(frame.model.z) * TAPS + tap);
        let sideways = sqrt(share.x);
        let direction = sqrt(1.0 - share.x) * normal
            + sideways * (cos(TURN * share.y) * right + sin(TURN * share.y) * up);
        let point = here + 0.004 * frame.model.x * normal + share.z * reach * direction;
        let relative = point - frame.eye_near.xyz;
        let distance = dot(relative, frame.forward_far.xyz);
        var ndc = vec2<f32>(
            dot(relative, frame.right_scale.xyz) * frame.right_scale.w,
            dot(relative, frame.up_scale.xyz) * frame.up_scale.w,
        );
        if is_perspective() {
            ndc /= max(distance, frame.eye_near.w);
        }
        let place = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * frame.picture_offset.xy
            + frame.picture_offset.zw;
        if any(place < vec2<f32>(0.0)) || any(place >= frame.target_line_opacity.xy) {
            continue;
        }
        let nearness = depth_at(vec2<i32>(place));
        if nearness <= 0.0 {
            continue;
        }
        let gap = distance - distance_of(nearness);
        if gap > 0.004 * frame.model.x && gap < reach {
            hidden += 1.0 - share.z * share.z;
        }
    }
    return 1.0 - hidden / f32(TAPS);
}

fn reaches_light(here: vec3<f32>, normal: vec3<f32>) -> f32 {
    let point = here + 0.004 * frame.model.x * normal;
    let relative = point - light.eye_near.xyz;
    let share = vec2<f32>(
        dot(relative, light.right_scale.xyz) * light.right_scale.w * 0.5 + 0.5,
        0.5 - dot(relative, light.up_scale.xyz) * light.up_scale.w * 0.5,
    );
    let size = vec2<f32>(textureDimensions(shadow_depth));
    if any(share < vec2<f32>(0.0)) || any(share >= vec2<f32>(1.0)) {
        return 1.0;
    }
    let nearest = textureLoad(shadow_depth, vec2<i32>(share * size), 0);
    let nearness = 1.0 - dot(relative, light.forward_far.xyz) / light.forward_far.w;
    return select(1.0, 0.0, nearest > nearness + 0.0002);
}

@fragment
fn shade(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let nearness = depth_at(pixel);
    if nearness <= 0.0 {
        discard;
    }
    let here = position_at(pixel, nearness);
    var normal = cross(
        slope(pixel, vec2<i32>(1, 0), here, nearness) / frame.model.x,
        slope(pixel, vec2<i32>(0, 1), here, nearness) / frame.model.x,
    );
    if dot(normal, normal) == 0.0 {
        discard;
    }
    normal = normalize(normal);
    var toward = frame.forward_far.xyz;
    if is_perspective() {
        toward = here - frame.eye_near.xyz;
    }
    if dot(normal, toward) > 0.0 {
        normal = -normal;
    }
    let direct = (1.0 - AMBIENT) * abs(dot(normal, LIGHT));
    let wanted = u32(frame.model.y);
    var ambient_left = AMBIENT;
    var direct_left = direct;
    if (wanted & 1u) != 0u {
        ambient_left *= openness(pixel, here, normal);
    }
    if (wanted & 2u) != 0u {
        if dot(normal, LIGHT) <= 0.0 {
            direct_left = 0.0;
        } else {
            direct_left *= reaches_light(here, normal);
        }
    }
    return vec4<f32>(vec3<f32>((ambient_left + direct_left) / (AMBIENT + direct)), 1.0);
}
