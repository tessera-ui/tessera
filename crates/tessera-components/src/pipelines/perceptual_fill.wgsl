struct Uniforms {
    raster_rect: vec4<f32>,
    clip_rect: vec4<f32>,
    rect: vec4<f32>,
    viewport_scene: vec4<f32>,
    color: vec4<f32>,
    corner: vec4<f32>,
    stroke_color: vec4<f32>,
    stroke_start_joint: vec4<f32>,
    stroke_end_width: vec4<f32>,
    outline: vec4<f32>,
    path_points: array<vec4<f32>, 7>,
    path_params: vec4<f32>,
};
@group(0) @binding(0) var<storage, read> instances: array<Uniforms>;
@group(0) @binding(1) var backdrop: texture_2d<f32>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) instance: u32,
    @location(1) @interpolate(flat) clip_rect: vec4<f32>,
    @location(2) @interpolate(flat) rect: vec4<f32>,
    @location(3) @interpolate(flat) scene_outline_stroke: vec4<f32>,
    @location(4) @interpolate(flat) color: vec4<f32>,
    @location(5) @interpolate(flat) corner: vec4<f32>,
    @location(6) @interpolate(flat) grad_meta: vec2<f32>,
};

fn encode(value: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(value, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, value * 12.92, value <= vec3(0.0031308));
}
fn decode(value: vec3<f32>) -> vec3<f32> {
    return select(pow((value + 0.055) / 1.055, vec3(2.4)), value / 12.92, value <= vec3(0.04045));
}

fn sample_stops(u: Uniforms, count: u32, t: f32) -> vec4<f32> {
    let clamped = clamp(t, 0.0, 1.0);
    if count <= 1u {
        return u.path_points[0];
    }
    let scaled = clamped * f32(count - 1u);
    let idx = min(u32(floor(scaled)), count - 2u);
    let frac = scaled - f32(idx);
    return mix(u.path_points[idx], u.path_points[idx + 1u], frac);
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> VertexOut {
    let u = instances[instance];
    let corners = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0));
    let window = u.raster_rect.xy + corners[index] * u.raster_rect.zw;
    let ndc = window / u.viewport_scene.xy * 2.0 - 1.0;
    return VertexOut(
        vec4(ndc.x, -ndc.y, 0.0, 1.0),
        instance,
        u.clip_rect,
        u.rect,
        vec4(u.viewport_scene.z, u.viewport_scene.w, u.outline.x, u.stroke_color.a),
        u.color,
        u.corner,
        u.outline.yz,
    );
}

@vertex
fn vs_main_srgb(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> VertexOut {
    let u = instances[instance];
    let corners = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0));
    let window = u.raster_rect.xy + corners[index] * u.raster_rect.zw;
    let ndc = window / u.viewport_scene.xy * 2.0 - 1.0;
    var color = u.color;
    if u.outline.y <= 0.5 {
        color = vec4(encode(color.rgb), color.a);
    }
    return VertexOut(
        vec4(ndc.x, -ndc.y, 0.0, 1.0),
        instance,
        u.clip_rect,
        u.rect,
        vec4(u.viewport_scene.z, u.viewport_scene.w, u.outline.x, u.stroke_color.a),
        color,
        u.corner,
        u.outline.yz,
    );
}

fn continuous_box_sdf(p_abs: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let c0 = 1.52866495;
    let c1 = -0.528664947;
    let r = clamp(radius, 0.0, max(min(half_size.x, half_size.y), 0.0));
    if r <= 0.0 {
        return max(p_abs.x - half_size.x, p_abs.y - half_size.y);
    }
    let len = r * c0;
    if len <= half_size.x && len <= half_size.y && p_abs.x <= half_size.x - len && p_abs.y <= half_size.y - len {
        return max(p_abs.x - half_size.x, p_abs.y - half_size.y);
    }
    let wx = select(clamp((len - half_size.x) / (len - r), 0.0, 1.0), 0.0, len == r);
    let wy = select(clamp((len - half_size.y) / (len - r), 0.0, 1.0), 0.0, len == r);
    let extent = len + (r - len) * max(wx, wy);
    let qe = p_abs - half_size + extent;
    let u = max(vec2(0.0), (p_abs - half_size + len) / len);
    let norm = length(u);
    let hi = max(u.x, u.y);
    let lo = min(u.x, u.y);
    let t = select(clamp(lo / hi, 0.0, 1.0), 0.0, hi == 0.0);
    let poly = (((-0.926054 * t + 3.15601) * t - 3.64122) * t + 1.26803) * t + 0.268531;
    let denom = 1.0 - t * t * clamp(norm, 0.0, 1.0) * poly;
    let continuous = norm + 1.0 - 1.0 / denom;
    let circle = length(max(vec2(0.0), u * c0 + c1)) * 0.654166 + 0.345834;
    let fx = continuous + (circle - continuous) * wx;
    let fy = continuous + (circle - continuous) * wy;
    let s = select(-1.0, 1.0, u.y > u.x);
    let w = clamp(0.5 - s + s * t, 0.0, 1.0);
    let f = fx + (fy - fx) * w - 1.0;
    return min(max(qe.x, qe.y), 0.0) + len * f;
}

struct FillEval {
    fill_rgb: vec3<f32>,
    alpha: f32,
    stroke_alpha: f32,
};

fn eval_main(input: VertexOut) -> FillEval {
    let position = input.position;
    let rect = input.rect;
    let clip_rect = input.clip_rect;
    let corner = input.corner;
    let outline_width = input.scene_outline_stroke.z;
    let stroke_color_a = input.scene_outline_stroke.w;
    let half_size = rect.zw * 0.5;
    let radii = corner.xy;
    let p_abs = abs(position.xy - rect.xy - half_size);
    let point = p_abs - half_size;
    var distance = continuous_box_sdf(p_abs, half_size, radii.x);
    if radii.x != radii.y {
        let q = point + radii;
        distance = max(point.x, point.y);
        if all(q > vec2(0.0)) {
            let normalized = q / max(radii, vec2(0.000001));
            let gradient = q / max(radii * radii, vec2(0.000001));
            distance = length(normalized) * (length(normalized) - 1.0) / max(length(gradient), 0.000001);
        }
    }
    var coverage = clamp(0.5 - distance / corner.z, 0.0, 1.0);
    if outline_width > 0.0 {
        let inner_half = max(half_size - outline_width, vec2(0.0));
        let inner_radius = max(radii.x - outline_width, 0.0);
        let inner_distance = continuous_box_sdf(p_abs, inner_half, inner_radius);
        let inner_coverage = clamp(0.5 - inner_distance / corner.z, 0.0, 1.0);
        coverage = max(coverage - inner_coverage, 0.0);
    }
    if corner.w >= 0.0 {
        let clip_half_size = clip_rect.zw * 0.5;
        let clip_abs = abs(position.xy - clip_rect.xy - clip_half_size);
        let clip_distance = continuous_box_sdf(clip_abs, clip_half_size, corner.w);
        coverage = min(coverage, clamp(0.5 - clip_distance / corner.z, 0.0, 1.0));
    }
    var fill_color = input.color;
    let grad_mode = input.grad_meta.x;
    let grad_count = u32(input.grad_meta.y);
    if grad_mode > 0.5 && grad_count >= 2u {
        let u = instances[input.instance];
        let t = select(
            (position.y - rect.y) / max(rect.w, 0.000001),
            (position.x - clip_rect.x) / max(clip_rect.z, 0.000001),
            grad_mode < 1.5,
        );
        fill_color = sample_stops(u, grad_count, t);
    }
    let alpha = fill_color.a * coverage;
    var stroke_alpha = 0.0;
    if stroke_color_a > 0.0 {
        let u = instances[input.instance];
        let local = position.xy - rect.xy;
        let start = u.stroke_start_joint.xy * rect.zw;
        let joint = u.stroke_start_joint.zw * rect.zw;
        let end = u.stroke_end_width.xy * rect.zw;
        let stroke_distance = min(segment_distance(local, start, joint), segment_distance(local, joint, end));
        var stroke_coverage = clamp(u.stroke_end_width.z * 0.5 + 0.5 - stroke_distance, 0.0, 1.0);
        if u.stroke_end_width.w > 0.5 {
            let grid = floor(local - vec2(0.5)) + vec2(0.5);
            let fraction = fract(local - vec2(0.5));
            stroke_coverage = mix(
                mix(mask_coverage(u, grid, start, joint, end), mask_coverage(u, grid + vec2(1.0, 0.0), start, joint, end), fraction.x),
                mix(mask_coverage(u, grid + vec2(0.0, 1.0), start, joint, end), mask_coverage(u, grid + vec2(1.0), start, joint, end), fraction.x),
                fraction.y,
            );
        }
        if u.path_params.z > 0.5 {
            let grid = floor(local - vec2(0.5)) + vec2(0.5);
            let fraction = fract(local - vec2(0.5));
            stroke_coverage = mix(
                mix(path_coverage(u, grid), path_coverage(u, grid + vec2(1.0, 0.0)), fraction.x),
                mix(path_coverage(u, grid + vec2(0.0, 1.0)), path_coverage(u, grid + vec2(1.0)), fraction.x),
                fraction.y,
            );
        }
        stroke_alpha = stroke_color_a * stroke_coverage * coverage;
    }
    return FillEval(fill_color.rgb, alpha, stroke_alpha);
}

@fragment
fn fs_main(input: VertexOut) -> @location(0) vec4<f32> {
    let eval = eval_main(input);
    let alpha = eval.alpha;
    let stroke_alpha = eval.stroke_alpha;
    if alpha == 0.0 && stroke_alpha == 0.0 { discard; }
    if stroke_alpha == 0.0 && alpha >= 1.0 {
        return vec4(eval.fill_rgb, 1.0);
    }
    let scene_origin = input.scene_outline_stroke.xy;
    let background = textureLoad(backdrop, vec2<i32>(floor(input.position.xy - scene_origin)), 0);
    let straight = encode(background.rgb / max(background.a, 0.000001));
    let fill_alpha = background.a + alpha * (1.0 - background.a);
    let fill = encode(eval.fill_rgb) * alpha + straight * background.a * (1.0 - alpha);
    if stroke_alpha == 0.0 {
        return vec4(decode(fill / fill_alpha) * fill_alpha, fill_alpha);
    }
    let stroke_rgb = instances[input.instance].stroke_color.rgb;
    let output_alpha = fill_alpha + stroke_alpha * (1.0 - fill_alpha);
    let color = (encode(stroke_rgb) * stroke_alpha + fill * (1.0 - stroke_alpha)) / output_alpha;
    return vec4(decode(color) * output_alpha, output_alpha);
}

@fragment
fn fs_main_srgb(input: VertexOut) -> @location(0) vec4<f32> {
    let eval = eval_main(input);
    if eval.alpha == 0.0 && eval.stroke_alpha == 0.0 { discard; }
    let fg = select(eval.fill_rgb, encode(eval.fill_rgb), input.grad_meta.x > 0.5);
    if eval.stroke_alpha == 0.0 {
        return vec4(fg * eval.alpha, eval.alpha);
    }
    let st = encode(instances[input.instance].stroke_color.rgb);
    let src_a = eval.alpha + eval.stroke_alpha * (1.0 - eval.alpha);
    let src_rgb = st * eval.stroke_alpha + fg * eval.alpha * (1.0 - eval.stroke_alpha);
    return vec4(src_rgb, src_a);
}

fn segment_distance(point: vec2<f32>, start: vec2<f32>, end: vec2<f32>) -> f32 {
    let line = end - start;
    let fraction = clamp(dot(point - start, line) / max(dot(line, line), 0.000001), 0.0, 1.0);
    return length(point - start - fraction * line);
}

fn capsule_coverage(point: vec2<f32>, radius: f32, stretch: vec2<f32>) -> f32 {
    let distance = length(point);
    // Project a screen pixel onto the edge normal after stretching the cap.
    // A fixed ramp in capsule space loses coverage at oblique edges.
    let gradient = point / stretch;
    let footprint = (gradient.x + gradient.y) / max(distance, 0.000001);
    return clamp(0.5 - (distance - radius) / max(footprint, 0.000001), 0.0, 1.0);
}

struct SweepEval {
    track_rgb: vec3<f32>,
    track_alpha: f32,
    accent_rgb: vec3<f32>,
    accent_alpha: f32,
    opacity: f32,
    scene_origin: vec2<f32>,
};

fn eval_sweep(input: VertexOut) -> SweepEval {
    let position = input.position;
    let u = instances[input.instance];
    let local = position.xy - u.rect.xy;
    let profile = u.corner;
    let motion = u.stroke_start_joint;
    let opacity = u.stroke_end_width.x;
    let radius = profile.x * 0.5;
    let extent = u.rect.z;
    let y = abs(local.y - u.rect.w * 0.5);
    let cap = max(abs(local.x - extent * 0.5) - max(extent * 0.5 - radius, 0.0), 0.0);
    let coverage = capsule_coverage(vec2(cap, y), radius, vec2(1.0));
    if coverage <= 0.0 { discard; }

    let x = select(local.x, extent - local.x, motion.w > 0.5) - profile.y;
    let tip = max((abs(x - profile.z * 0.5) - profile.z * 0.5) / motion.x + radius, 0.0);
    let highlight = min(coverage, capsule_coverage(vec2(tip, y / motion.y), radius, motion.xy));
    let gradient = mix(motion.z, 1.0, clamp(x / max(0.6 * profile.z, 0.000001), 0.0, 1.0));
    let bottom = clamp(local.y - u.rect.w * 0.5 - radius + 1.5, 0.0, 1.0);
    let track_alpha = (u.color.a + profile.w * bottom) * coverage;
    let accent_alpha = u.stroke_color.a * highlight * gradient;
    return SweepEval(u.color.rgb, track_alpha, u.stroke_color.rgb, accent_alpha, opacity, u.viewport_scene.zw);
}

@fragment
fn fs_sweep(input: VertexOut) -> @location(0) vec4<f32> {
    let eval = eval_sweep(input);
    let background = textureLoad(backdrop, vec2<i32>(floor(input.position.xy - eval.scene_origin)), 0);
    let premultiplied = encode(background.rgb / max(background.a, 0.000001)) * background.a;
    let track = mix(premultiplied, encode(eval.track_rgb), eval.track_alpha);
    let track_coverage = mix(background.a, 1.0, eval.track_alpha);
    let foreground = mix(track, encode(eval.accent_rgb), eval.accent_alpha);
    let output_alpha = mix(background.a, mix(track_coverage, 1.0, eval.accent_alpha), eval.opacity);
    let straight = mix(premultiplied, foreground, eval.opacity) / max(output_alpha, 0.000001);
    return vec4(decode(straight) * output_alpha, output_alpha);
}

@fragment
fn fs_sweep_srgb(input: VertexOut) -> @location(0) vec4<f32> {
    let eval = eval_sweep(input);
    let combined_a = eval.track_alpha + eval.accent_alpha * (1.0 - eval.track_alpha);
    let combined_rgb = encode(eval.accent_rgb) * eval.accent_alpha
        + encode(eval.track_rgb) * eval.track_alpha * (1.0 - eval.accent_alpha);
    return vec4(combined_rgb * eval.opacity, combined_a * eval.opacity);
}

fn eval_spokes(input: VertexOut) -> f32 {
    let position = input.position;
    let u = instances[input.instance];
    let diagonal = inverseSqrt(2.0);
    let directions = array<vec2<f32>, 8>(
        vec2(0.0, -1.0), vec2(diagonal, -diagonal), vec2(1.0, 0.0), vec2(diagonal, diagonal),
        vec2(0.0, 1.0), vec2(-diagonal, diagonal), vec2(-1.0, 0.0), vec2(-diagonal, -diagonal),
    );
    let point = position.xy - u.rect.xy - u.rect.zw * 0.5;
    let profile = u.corner;
    let weights = array<vec4<f32>, 2>(u.stroke_color, u.stroke_start_joint);
    var transmission = 1.0;
    for (var i = 0u; i < 8u; i++) {
        let axis = directions[i];
        let distance = segment_distance(point, axis * profile.x, axis * profile.y) - profile.z;
        let coverage = clamp(0.5 - distance / profile.w, 0.0, 1.0);
        transmission *= 1.0 - coverage * weights[i / 4u][i % 4u];
    }
    return u.color.a * (1.0 - transmission);
}

@fragment
fn fs_spokes(input: VertexOut) -> @location(0) vec4<f32> {
    let alpha = eval_spokes(input);
    if alpha <= 0.0 { discard; }
    let u = instances[input.instance];
    let background = textureLoad(backdrop, vec2<i32>(floor(input.position.xy - u.viewport_scene.zw)), 0);
    let straight = encode(background.rgb / max(background.a, 0.000001));
    let remaining = background.a * (1.0 - alpha);
    let output_alpha = remaining + alpha;
    let color = (encode(u.color.rgb) * alpha + straight * remaining) / output_alpha;
    return vec4(decode(color) * output_alpha, output_alpha);
}

@fragment
fn fs_spokes_srgb(input: VertexOut) -> @location(0) vec4<f32> {
    let alpha = eval_spokes(input);
    if alpha <= 0.0 { discard; }
    let u = instances[input.instance];
    return vec4(encode(u.color.rgb) * alpha, alpha);
}

fn dial_coverage(u: Uniforms, point: vec2<f32>) -> f32 {
    let size = u.rect.zw;
    let shape = u.corner;
    var distance = 0.0;
    if shape.w > 1.5 {
        let half = size * 0.5;
        let radius = min(half.x, half.y);
        let q = abs(point) - half + vec2(radius);
        distance = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    } else {
        let stroke = shape.x;
        let radius = min(size.x, size.y) * 0.5 - stroke * 0.5;
        distance = abs(length(point) - radius) - stroke * 0.5;
        if shape.w < 0.5 {
            var angle = degrees(atan2(point.y, point.x)) - shape.y;
            angle = angle - floor(angle / 360.0) * 360.0;
            if angle > shape.z {
                let start = radians(shape.y);
                let end = radians(shape.y + shape.z);
                let start_cap = length(point - vec2(cos(start), sin(start)) * radius) - stroke * 0.5;
                let end_cap = length(point - vec2(cos(end), sin(end)) * radius) - stroke * 0.5;
                distance = min(start_cap, end_cap);
            }
        }
    }
    var coverage = clamp(0.5 - distance, 0.0, 1.0);
    let marker = u.stroke_color;
    if marker.z > 0.0 {
        let from_marker = length(point - marker.xy);
        coverage = coverage * clamp(from_marker - marker.z + 0.5, 0.0, 1.0);
        if marker.w > 0.0 {
            coverage = max(coverage, clamp(0.5 - (from_marker - marker.w), 0.0, 1.0));
        }
    }
    return coverage;
}

fn eval_dial(input: VertexOut) -> vec4<f32> {
    let position = input.position;
    let u = instances[input.instance];
    let point = position.xy - u.rect.xy - u.rect.zw * 0.5;
    let coverage = dial_coverage(u, point);
    if coverage <= 0.0 { discard; }
    var dial_color = u.color;
    let grad_count = u32(u.outline.z);
    if grad_count >= 2u {
        let shape = u.corner;
        var angle = degrees(atan2(point.y, point.x)) - shape.y;
        angle = angle - floor(angle / 360.0) * 360.0;
        var t_raw = angle / max(shape.z, 0.000001);
        if shape.w < 0.5 && angle > shape.z {
            let stroke = shape.x;
            let radius = min(u.rect.z, u.rect.w) * 0.5 - stroke * 0.5;
            let start = radians(shape.y);
            let end = radians(shape.y + shape.z);
            let start_dist = length(point - vec2(cos(start), sin(start)) * radius);
            let end_dist = length(point - vec2(cos(end), sin(end)) * radius);
            t_raw = select(1.0, 0.0, start_dist <= end_dist);
        }
        let t = mix(u.path_params.x, u.path_params.y, clamp(t_raw, 0.0, 1.0));
        dial_color = sample_stops(u, grad_count, t);
    }
    return vec4(dial_color.rgb, dial_color.a * coverage);
}

@fragment
fn fs_dial(input: VertexOut) -> @location(0) vec4<f32> {
    let dial = eval_dial(input);
    let alpha = dial.a;
    if alpha <= 0.0 { discard; }
    let u = instances[input.instance];
    let background = textureLoad(backdrop, vec2<i32>(floor(input.position.xy - u.viewport_scene.zw)), 0);
    let straight = encode(background.rgb / max(background.a, 0.000001));
    let remaining = background.a * (1.0 - alpha);
    let output_alpha = remaining + alpha;
    let color = (encode(dial.rgb) * alpha + straight * remaining) / output_alpha;
    return vec4(decode(color) * output_alpha, output_alpha);
}

@fragment
fn fs_dial_srgb(input: VertexOut) -> @location(0) vec4<f32> {
    let dial = eval_dial(input);
    if dial.a <= 0.0 { discard; }
    return vec4(encode(dial.rgb) * dial.a, dial.a);
}

fn mask_coverage(u: Uniforms, point: vec2<f32>, start: vec2<f32>, joint: vec2<f32>, end: vec2<f32>) -> f32 {
    let distance = min(segment_distance(point, start, joint), segment_distance(point, joint, end));
    return clamp(u.stroke_end_width.z * 0.5 + 0.5 - distance, 0.0, 1.0);
}

fn path_point(u: Uniforms, index: u32) -> vec2<f32> {
    let pair = u.path_points[index / 2u];
    return select(pair.xy, pair.zw, index % 2u == 1u) * u.rect.zw;
}

fn path_coverage(u: Uniforms, point: vec2<f32>) -> f32 {
    var distance = length(point - u.path_points[6].zw * u.rect.zw) - u.path_params.y;
    for (var curve = 0u; curve < 4u; curve++) {
        let a = path_point(u, curve * 3u);
        let b = path_point(u, curve * 3u + 1u);
        let c = path_point(u, curve * 3u + 2u);
        let d = path_point(u, curve * 3u + 3u);
        var previous = a;
        for (var step = 1u; step <= 24u; step++) {
            let t = f32(step) / 24.0;
            let blend = 1.0 - t;
            let next = blend*blend*blend*a + 3.0*blend*blend*t*b + 3.0*blend*t*t*c + t*t*t*d;
            distance = min(distance, segment_distance(point, previous, next) - u.path_params.x * 0.5);
            previous = next;
        }
    }
    return clamp(0.5 - distance, 0.0, 1.0);
}
