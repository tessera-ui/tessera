struct ShapeUniforms {
    corner_radii: vec4f,       // x:tl, y:tr, z:br, w:bl
    corner_g2: vec4f,          // x:tl, y:tr, z:br, w:bl
    primary_color: vec4f,
    border_color: vec4f,
    render_mode: f32,
    ripple_params: vec4f,
    ripple_color: vec4f,
    border_width: f32,         // outline width, or the Gaussian sigma of a shadow
    position: vec4f,           // x, y, width, height
    screen_size: vec2f,
};

const MODE_FILL: f32 = 0.0;
const MODE_OUTLINE: f32 = 1.0;
const MODE_SCALED_FILL: f32 = 2.0;
const MODE_RIPPLE_FILL: f32 = 3.0;
const MODE_RIPPLE_OUTLINE: f32 = 4.0;
const MODE_RIPPLE_FILLED_OUTLINE: f32 = 5.0;
const MODE_SHADOW: f32 = 6.0;
const SHADOW_ROWS: i32 = 6;
const CONTINUOUS_INSET_LUT = array<f32, 33>(
    1.000000, 0.997959, 0.991694, 0.980742, 0.964178, 0.940275, 0.905746, 0.854498,
    0.782287, 0.707814, 0.646250, 0.594007, 0.547083, 0.503362, 0.461744, 0.421634,
    0.382694, 0.344706, 0.307484, 0.270794, 0.234316, 0.197826, 0.161918, 0.127115,
    0.094852, 0.066750, 0.043845, 0.026564, 0.014797, 0.007822, 0.004157, 0.001743,
    0.000000
);

const EPS_DISCARD: f32 = 0.001;

struct ShapeInstances {
    instances: array<ShapeUniforms>,
};

@group(0) @binding(0)
var<storage, read> uniforms: ShapeInstances;

struct VertexInput {
    @location(0) position: vec2f,
    @builtin(instance_index) instance_index: u32,
};

// Per-instance shape data is forwarded as flat interpolants because mobile
// GPUs may service fragment storage-buffer reads per pixel, making large shape
// fills bandwidth-bound. The fragment shader only reads the storage buffer for
// rare scaled/ripple fields that do not fit in the hot interpolant set.
struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) @interpolate(flat) rect: vec4f, // x, y, width, height in pixels
    @location(1) @interpolate(flat) corner_radii: vec4f,
    @location(2) @interpolate(flat) corner_g2: vec4f,
    @location(3) @interpolate(flat) primary_color: vec4f,
    @location(4) @interpolate(flat) mode_params: vec2f, // render_mode, border_width
    @location(5) @interpolate(flat) instance_index: u32,
    @location(6) @interpolate(flat) srgb_alpha: f32,
};

fn build_vertex_output(in: VertexInput, preencode_srgb: bool) -> VertexOutput {
    let instance = uniforms.instances[in.instance_index];
    let screen_dimensions = instance.screen_size;

    // `in.position` is the unit quad vertex (0,0 to 1,1).
    // `instance.position` is the rect (x, y, width, height) in pixels.
    let instance_pos = instance.position.xy;
    let instance_size = instance.position.zw;
    // Shadows extend three sigma beyond the shape they blur.
    let pad = select(0.0, 3.0 * instance.border_width, instance.render_mode == MODE_SHADOW);

    // Calculate the vertex's final pixel position.
    let pixel_pos = instance_pos - pad + in.position * (instance_size + 2.0 * pad);

    // Convert final pixel position to NDC for the rasterizer.
    let clip_pos = vec2<f32>(
        (pixel_pos.x / screen_dimensions.x) * 2.0 - 1.0,
        (pixel_pos.y / screen_dimensions.y) * -2.0 + 1.0
    );

    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_pos, 0.0, 1.0);
    out.rect = instance.position;
    out.corner_radii = instance.corner_radii;
    out.corner_g2 = instance.corner_g2;
    out.primary_color = instance.primary_color;
    out.mode_params = vec2f(instance.render_mode, instance.border_width);
    out.instance_index = in.instance_index;
    out.srgb_alpha = instance.primary_color.a;
    let non_ripple = instance.render_mode == MODE_FILL
        || instance.render_mode == MODE_OUTLINE
        || instance.render_mode == MODE_SCALED_FILL
        || instance.render_mode == MODE_SHADOW;
    if preencode_srgb && non_ripple {
        let rgb = instance.primary_color.rgb;
        let a = instance.primary_color.a;
        if max(rgb.r, max(rgb.g, rgb.b)) <= 1e-4 && a < 1.0 {
            out.srgb_alpha = 1.0 - pow(max(1.0 - a, 0.0), 1.0 / 2.2);
        }
        out.primary_color = vec4f(srgb_encode(rgb), a);
    }
    return out;
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    return build_vertex_output(in, false);
}

@vertex
fn vs_main_srgb(in: VertexInput) -> VertexOutput {
    return build_vertex_output(in, true);
}

fn continuous_corner_sdf(ap: vec2f, b: vec2f, radius: f32) -> f32 {
    let c0 = 1.52866495;
    let c1 = -0.528664947;
    let r = clamp(radius, 0.0, max(min(b.x, b.y), 0.0));
    if r <= 0.0 {
        return max(ap.x - b.x, ap.y - b.y);
    }
    let len = r * c0;
    let wx = select(clamp((len - b.x) / (len - r), 0.0, 1.0), 0.0, len == r);
    let wy = select(clamp((len - b.y) / (len - r), 0.0, 1.0), 0.0, len == r);
    let extent = len + (r - len) * max(wx, wy);
    let qe = ap - b + extent;
    let u = max(vec2f(0.0), (ap - b + len) / len);
    let norm = length(u);
    let hi = max(u.x, u.y);
    let lo = min(u.x, u.y);
    let t = select(clamp(lo / hi, 0.0, 1.0), 0.0, hi == 0.0);
    let poly = (((-0.926054 * t + 3.15601) * t - 3.64122) * t + 1.26803) * t + 0.268531;
    let denom = 1.0 - t * t * clamp(norm, 0.0, 1.0) * poly;
    let continuous = norm + 1.0 - 1.0 / denom;
    let circle = length(max(vec2f(0.0), u * c0 + c1)) * 0.654166 + 0.345834;
    let fx = continuous + (circle - continuous) * wx;
    let fy = continuous + (circle - continuous) * wy;
    let s = select(-1.0, 1.0, u.y > u.x);
    let w = clamp(0.5 - s + s * t, 0.0, 1.0);
    let f = fx + (fy - fx) * w - 1.0;
    return min(max(qe.x, qe.y), 0.0) + len * f;
}

fn sample_continuous_corner(p: vec2f, b: vec2f, radius: f32) -> vec3f {
    let ap = abs(p);
    let r = clamp(radius, 0.0, max(min(b.x, b.y), 0.0));
    if r <= 0.0 {
        let q = ap - b;
        let outside = max(q, vec2f(0.0));
        let len_out = length(outside);
        var grad: vec2f;
        if len_out > 0.0 {
            grad = outside / len_out;
        } else if q.x > q.y {
            grad = vec2f(1.0, 0.0);
        } else {
            grad = vec2f(0.0, 1.0);
        }
        return vec3f(len_out + min(max(q.x, q.y), 0.0), grad * sign(p));
    }
    let len = r * 1.52866495;
    let in_x_flat = ap.x <= b.x - len;
    let in_y_flat = ap.y <= b.y - len;
    if b.x >= len && b.y >= len && (in_x_flat || in_y_flat) {
        let q = ap - b;
        let dist = max(q.x, q.y);
        let grad = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), q.x > q.y);
        return vec3f(dist, grad * sign(p));
    }
    let dist = continuous_corner_sdf(ap, b, r);
    var grad: vec2f;
    if in_x_flat && in_y_flat {
        grad = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), (ap.x - b.x) > (ap.y - b.y));
    } else if in_x_flat {
        grad = vec2f(0.0, 1.0);
    } else if in_y_flat {
        grad = vec2f(1.0, 0.0);
    } else {
        let eps = max(1e-3 * r, 1e-3);
        let gx = (continuous_corner_sdf(ap + vec2f(eps, 0.0), b, r)
            - continuous_corner_sdf(ap - vec2f(eps, 0.0), b, r))
            / (2.0 * eps);
        let gy = (continuous_corner_sdf(ap + vec2f(0.0, eps), b, r)
            - continuous_corner_sdf(ap - vec2f(0.0, eps), b, r))
            / (2.0 * eps);
        grad = vec2f(gx, gy);
    }
    return vec3f(dist, grad * sign(p));
}

// p: point to sample (in object space, centered at 0,0)
// b: half-size of the box
// r: corner radii (tl, tr, br, bl) -> (x, y, z, w)
// k: exponent for p-norm per corner (negative encodes continuous G2 curve)
fn sample_g2_rounded_box(p: vec2f, b: vec2f, r: vec4f, k: vec4f) -> vec3f {
    // Select radius based on the quadrant p is in.
    // In our local coordinates, p.y is negative for the top half and positive for the bottom half.
    var radius: f32;
    var corner_k: f32;
    if (p.y < 0.0) { // Top half
        if (p.x < 0.0) { // Top-Left
            radius = r.x;
            corner_k = k.x;
        } else { // Top-Right
            radius = r.y;
            corner_k = k.y;
        }
    } else { // Bottom half
        if (p.x < 0.0) { // Bottom-Left
            radius = r.w;
            corner_k = k.w;
        } else { // Bottom-Right
            radius = r.z;
            corner_k = k.z;
        }
    }

    if corner_k < 0.0 {
        return sample_continuous_corner(p, b, radius);
    }

    let q = abs(p) - b + radius;

    let v_x = max(q.x, 0.0);
    let v_y = max(q.y, 0.0);

    var dist_corner_shape: f32;
    let axis_aligned = v_x == 0.0 || v_y == 0.0;
    if abs(corner_k - 2.0) < 0.001 || axis_aligned {
        dist_corner_shape = length(vec2f(v_x, v_y));
    } else {
        dist_corner_shape = pow(pow(v_x, corner_k) + pow(v_y, corner_k), 1.0 / corner_k);
    }

    var gradient: vec2f;
    if dist_corner_shape > 0.0 {
        let unit = vec2f(v_x, v_y) / dist_corner_shape;
        if abs(corner_k - 2.0) < 0.001 || axis_aligned {
            gradient = unit;
        } else {
            gradient = pow(unit, vec2f(corner_k - 1.0));
        }
    } else if q.x > q.y {
        gradient = vec2f(1.0, 0.0);
    } else {
        gradient = vec2f(0.0, 1.0);
    }
    return vec3f(dist_corner_shape + min(max(q.x, q.y), 0.0) - radius, gradient * sign(p));
}

fn is_ellipse(corner_radii: vec4f) -> bool {
    return corner_radii.x < 0.0;
}

fn sample_shape(p: vec2f, half_size: vec2f, corner_radii: vec4f, corner_g2: vec4f) -> vec3f {
    if is_ellipse(corner_radii) {
        return sample_ellipse(p, half_size);
    }
    return sample_g2_rounded_box(p, half_size, corner_radii, corner_g2);
}

// SDF for an ellipse
// p: point to sample
// r: radii of the ellipse
fn sample_ellipse(p: vec2f, r: vec2f) -> vec3f {
    if r.x <= 0.0 || r.y <= 0.0 {
        // Return a large value to prevent rendering if radii are invalid
        return vec3f(1.0e6, 0.0, 0.0);
    }
    // Scales the distance to be in pixel units, which is important for anti-aliasing.
    let scaled_length = length(p / r);
    let scale = min(r.x, r.y);
    let gradient = scale * p / (r * r * max(scaled_length, EPS_DISCARD));
    return vec3f((scaled_length - 1.0) * scale, gradient);
}

fn erf(x: f32) -> f32 {
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    r = r * r;
    return sign(x) * (1.0 - 1.0 / (r * r));
}

// Horizontal inset of a corner at `dy` into its band, for a p-norm corner of
// radius `r` and exponent `k`.
fn corner_inset(dy: f32, r: f32, k: f32) -> f32 {
    if dy <= 0.0 {
        return 0.0;
    }
    let y = min(dy, r);
    if abs(k - 2.0) < 0.001 {
        return r - sqrt(max(r * r - y * y, 0.0));
    }
    return r - pow(max(pow(r, k) - pow(y, k), 0.0), 1.0 / k);
}

// Horizontal inset of a continuous G2 corner at distance `edge_dy` from the top/bottom edge.
fn continuous_corner_inset_from_edge(edge_dy: f32, radius: f32, half_size: vec2f) -> f32 {
    let r = clamp(radius, 0.0, max(min(half_size.x, half_size.y), 0.0));
    let len = r * 1.52866495;
    let span_y = min(len, half_size.y);
    if r <= 0.0 || edge_dy >= span_y {
        return 0.0;
    }
    if half_size.x >= len && half_size.y >= len {
        let s = clamp(edge_dy / len, 0.0, 1.0);
        let t = sqrt(sqrt(s)) * 32.0;
        let idx = min(u32(t), 31u);
        let frac = t - f32(idx);
        return len * mix(CONTINUOUS_INSET_LUT[idx], CONTINUOUS_INSET_LUT[idx + 1u], frac);
    }
    if half_size.x <= r && half_size.y <= r {
        return corner_inset(r - edge_dy, r, 2.0);
    }
    let y = half_size.y - max(edge_dy, 0.0);
    var lo = 0.0;
    var hi = min(len, half_size.x);
    for (var i = 0; i < 6; i++) {
        let mid = 0.5 * (lo + hi);
        if continuous_corner_sdf(vec2f(half_size.x - mid, y), half_size, r) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (lo + hi);
}

// Horizontal span of the shape on row `y`.
fn shape_row(y: f32, half_size: vec2f, corner_radii: vec4f, corner_g2: vec4f) -> vec2f {
    if is_ellipse(corner_radii) {
        let t = y / max(half_size.y, EPS_DISCARD);
        let w = half_size.x * sqrt(max(1.0 - t * t, 0.0));
        return vec2f(-w, w);
    }
    let top = y < 0.0;
    let max_radius = min(half_size.x, half_size.y);
    let left_radius = min(select(corner_radii.w, corner_radii.x, top), max_radius);
    let right_radius = min(select(corner_radii.z, corner_radii.y, top), max_radius);
    let left_k = select(corner_g2.w, corner_g2.x, top);
    let right_k = select(corner_g2.z, corner_g2.y, top);
    let ay = abs(y);
    let edge_dy = half_size.y - ay;
    var left_inset: f32;
    if left_k < 0.0 {
        left_inset = continuous_corner_inset_from_edge(edge_dy, left_radius, half_size);
    } else {
        left_inset = corner_inset(ay - half_size.y + left_radius, left_radius, left_k);
    }
    var right_inset: f32;
    if left_radius == right_radius && left_k == right_k {
        right_inset = left_inset;
    } else if right_k < 0.0 {
        right_inset = continuous_corner_inset_from_edge(edge_dy, right_radius, half_size);
    } else {
        right_inset = corner_inset(ay - half_size.y + right_radius, right_radius, right_k);
    }
    return vec2f(-half_size.x + left_inset, half_size.x - right_inset);
}

// Coverage of the shape convolved with a Gaussian: exact along x, integrated
// numerically over the rows within three sigma.
fn shadow_coverage(p: vec2f, half_size: vec2f, corner_radii: vec4f, corner_g2: vec4f, sigma: f32) -> f32 {
    let low = max(-half_size.y, p.y - 3.0 * sigma);
    let high = min(half_size.y, p.y + 3.0 * sigma);
    if high <= low {
        return 0.0;
    }
    let scale = 0.70710678 / sigma;
    if !is_ellipse(corner_radii) {
        let max_r = min(half_size.x, half_size.y);
        let s_tl = min(corner_radii.x, max_r) * select(1.0, 1.52866495, corner_g2.x < 0.0);
        let s_tr = min(corner_radii.y, max_r) * select(1.0, 1.52866495, corner_g2.y < 0.0);
        let s_br = min(corner_radii.z, max_r) * select(1.0, 1.52866495, corner_g2.z < 0.0);
        let s_bl = min(corner_radii.w, max_r) * select(1.0, 1.52866495, corner_g2.w < 0.0);
        let top_span_y = min(max(s_tl, s_tr), half_size.y);
        let bot_span_y = min(max(s_bl, s_br), half_size.y);
        let left_span_x = min(max(s_tl, s_bl), half_size.x);
        let right_span_x = min(max(s_tr, s_br), half_size.x);
        let margin = 3.0 * sigma;
        let inside_x = p.x >= -half_size.x + left_span_x + margin
            && p.x <= half_size.x - right_span_x - margin;
        if inside_x
            && p.y >= -half_size.y + top_span_y + margin
            && p.y <= half_size.y - bot_span_y - margin
        {
            return 1.0;
        }
        if low >= -half_size.y + top_span_y && high <= half_size.y - bot_span_y {
            let fx = 0.5 * (erf((p.x + half_size.x) * scale) - erf((p.x - half_size.x) * scale));
            let fy = 0.5 * (erf((p.y + half_size.y) * scale) - erf((p.y - half_size.y) * scale));
            return clamp(fx * fy, 0.0, 1.0);
        }
        if inside_x {
            return clamp(
                0.5 * (erf((p.y + half_size.y) * scale) - erf((p.y - half_size.y) * scale)),
                0.0,
                1.0,
            );
        }
    }
    let step = (high - low) / f32(SHADOW_ROWS);
    var sum = 0.0;
    for (var i = 0; i < SHADOW_ROWS; i++) {
        let y = low + (f32(i) + 0.5) * step;
        let span = shape_row(y, half_size, corner_radii, corner_g2);
        let row = 0.5 * (erf((p.x - span.x) * scale) - erf((p.x - span.y) * scale));
        let dy = (p.y - y) / sigma;
        sum += row * exp(-0.5 * dy * dy);
    }
    return clamp(sum * step * 0.39894228 / sigma, 0.0, 1.0);
}

fn aa_mask(dist: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(-aa, aa, dist);
}

fn outline_mask(dist: f32, border_width: f32, aa: f32) -> f32 {
    let outer = 1.0 - smoothstep(-aa, aa, dist);
    let inner = 1.0 - smoothstep(-aa, aa, dist + border_width);
    return max(0.0, outer - inner);
}

// Calculate ripple effect based on distance from ripple center
fn calculate_ripple_mask(dist_to_center: f32, ripple_radius: f32, aa: f32) -> f32 {
    if ripple_radius <= 0.0 {
        return 0.0;
    }

    // Filled circle that expands over time, with a soft edge.
    return 1.0 - smoothstep(ripple_radius - aa, ripple_radius + aa, dist_to_center);
}

fn srgb_encode(c: vec3f) -> vec3f {
    return select(
        1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055,
        c * 12.92,
        c <= vec3f(0.0031308),
    );
}

fn encode_shape_color(rgb: vec3f, a: f32, srgb_blend: bool) -> vec4f {
    if !srgb_blend {
        return vec4f(rgb * a, a);
    }
    if max(rgb.r, max(rgb.g, rgb.b)) <= 1e-4 && a < 1.0 {
        let a_srgb = 1.0 - pow(max(1.0 - a, 0.0), 1.0 / 2.2);
        return vec4f(srgb_encode(rgb) * a_srgb, a_srgb);
    }
    return vec4f(srgb_encode(rgb) * a, a);
}

fn encode_preencoded_shape_color(rgb_srgb: vec3f, a: f32, precomputed_a_srgb: f32, full_mask: bool, srgb_blend: bool) -> vec4f {
    if !srgb_blend {
        return vec4f(rgb_srgb * a, a);
    }
    if full_mask {
        return vec4f(rgb_srgb * precomputed_a_srgb, precomputed_a_srgb);
    }
    if max(rgb_srgb.r, max(rgb_srgb.g, rgb_srgb.b)) <= 1e-4 && a < 1.0 {
        let a_srgb = 1.0 - pow(max(1.0 - a, 0.0), 1.0 / 2.2);
        return vec4f(rgb_srgb * a_srgb, a_srgb);
    }
    return vec4f(rgb_srgb * a, a);
}

fn fs_main_impl(in: VertexOutput, srgb_blend: bool) -> vec4f {
    let rect = in.rect;
    let size = rect.zw;
    let half_size = size * 0.5;
    // Fragment positions are framebuffer pixels; subtract the shape origin and
    // half extent to recover object-space coordinates, including shadow padding.
    let p_object = in.clip_position.xy - rect.xy - half_size;
    let corner_radii = in.corner_radii;
    let corner_g2 = in.corner_g2;
    let primary_color = in.primary_color;
    let mode = in.mode_params.x;
    let border_width = in.mode_params.y;

    if mode == MODE_SHADOW {
        let alpha = primary_color.a
            * shadow_coverage(p_object, half_size, corner_radii, corner_g2, border_width);
        if alpha <= EPS_DISCARD {
            discard;
        }
        if srgb_blend {
            let a_srgb = 1.0 - pow(max(1.0 - alpha, 0.0), 1.0 / 2.2);
            return vec4f(primary_color.rgb * a_srgb, a_srgb);
        }
        return vec4f(primary_color.rgb * alpha, alpha);
    }

    let plain_rect = corner_radii.x == 0.0
        && corner_radii.y == 0.0
        && corner_radii.z == 0.0
        && corner_radii.w == 0.0;
    if mode == MODE_FILL && plain_rect {
        let q = abs(p_object) - half_size;
        let shape_mask = aa_mask(max(q.x, q.y), 0.5);
        if shape_mask <= EPS_DISCARD {
            discard;
        }
        return encode_preencoded_shape_color(
            primary_color.rgb,
            primary_color.a * shape_mask,
            in.srgb_alpha,
            shape_mask >= 0.999,
            srgb_blend,
        );
    }

    var shape_sample: vec3f;
    if mode == MODE_SCALED_FILL {
        let local_scale = uniforms.instances[in.instance_index].ripple_params.xy;
        if any(local_scale <= vec2f(0.0)) {
            discard;
        }
        let source_sample = sample_shape(p_object / local_scale, half_size, corner_radii, corner_g2);
        shape_sample = vec3f(source_sample.x, source_sample.yz / local_scale);
    } else {
        shape_sample = sample_shape(p_object, half_size, corner_radii, corner_g2);
    }
    let dist = shape_sample.x;
    // Analytic gradients keep coverage independent of screen derivative-quad alignment.
    let dist_aa = max(0.5 * (abs(shape_sample.y) + abs(shape_sample.z)), EPS_DISCARD);
    let shape_mask = aa_mask(dist, dist_aa);

    if mode == MODE_FILL || mode == MODE_SCALED_FILL {
        if shape_mask <= EPS_DISCARD {
            discard;
        }
        return encode_preencoded_shape_color(
            primary_color.rgb,
            primary_color.a * shape_mask,
            in.srgb_alpha,
            shape_mask >= 0.999,
            srgb_blend,
        );
    }
    if mode == MODE_OUTLINE {
        if border_width <= 0.0 {
            discard;
        }
        let mask = outline_mask(dist, border_width, dist_aa);
        if mask <= EPS_DISCARD {
            discard;
        }
        return encode_preencoded_shape_color(
            primary_color.rgb,
            primary_color.a * mask,
            in.srgb_alpha,
            false,
            srgb_blend,
        );
    }
    if mode != MODE_RIPPLE_FILL
        && mode != MODE_RIPPLE_OUTLINE
        && mode != MODE_RIPPLE_FILLED_OUTLINE
    {
        discard;
    }

    let instance = uniforms.instances[in.instance_index];
    let ripple_params = instance.ripple_params;
    let ripple_color = instance.ripple_color;
    let ripple_center = ripple_params.xy;
    let ripple_radius = ripple_params.z;
    let ripple_alpha = ripple_params.w;
    let ripple_bounded = ripple_color.a > 0.5;
    let center_pixel = ripple_center * size;
    let dist_to_center_pixel = distance(p_object, center_pixel);
    let min_dimension = min(size.x, size.y);
    let dist_norm = dist_to_center_pixel / max(min_dimension, 1.0);
    let delta = p_object - center_pixel;
    let aa_ripple = max((abs(delta.x) + abs(delta.y)) / (max(dist_to_center_pixel, EPS_DISCARD) * max(min_dimension, 1.0)), EPS_DISCARD);

    var base_rgb: vec3f;
    var base_a: f32;
    if mode == MODE_RIPPLE_FILL {
        base_rgb = primary_color.rgb;
        base_a = primary_color.a * shape_mask;
    } else if mode == MODE_RIPPLE_OUTLINE {
        if border_width <= 0.0 {
            discard;
        }
        let mask = outline_mask(dist, border_width, dist_aa);
        base_rgb = primary_color.rgb;
        base_a = primary_color.a * mask;
    } else if border_width <= 0.0 {
        if shape_mask <= EPS_DISCARD {
            discard;
        }
        base_rgb = primary_color.rgb;
        base_a = primary_color.a * shape_mask;
    } else {
        let border_color = instance.border_color;
        let dist_inner_edge = dist + border_width;
        let t = smoothstep(-dist_aa, dist_aa, dist_inner_edge);
        let coverage_a = mix(primary_color.a, border_color.a, t);
        let coverage_pm_rgb = mix(
            primary_color.rgb * primary_color.a,
            border_color.rgb * border_color.a,
            t,
        );
        base_rgb = vec3f(0.0);
        if coverage_a > 0.0 {
            base_rgb = coverage_pm_rgb / coverage_a;
        }
        base_a = coverage_a * shape_mask;
    }

    let ripple_mask = calculate_ripple_mask(dist_norm, ripple_radius, aa_ripple);
    let bounded_mask = select(1.0, shape_mask, ripple_bounded);
    let overlay_a = clamp(ripple_mask * ripple_alpha * bounded_mask, 0.0, 1.0);

    let out_a = overlay_a + base_a * (1.0 - overlay_a);
    if out_a <= EPS_DISCARD {
        discard;
    }

    let out_pm_rgb = ripple_color.rgb * overlay_a + base_rgb * base_a * (1.0 - overlay_a);
    return encode_shape_color(out_pm_rgb / out_a, out_a, srgb_blend);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    return fs_main_impl(in, false);
}

@fragment
fn fs_main_srgb(in: VertexOutput) -> @location(0) vec4f {
    return fs_main_impl(in, true);
}
