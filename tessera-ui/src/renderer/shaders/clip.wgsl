struct Instance {
    bounds: vec4f,
    radii: vec4f,
    exponents: vec4f,
    viewport: vec2f,
    ellipse: u32,
    padding: u32,
}

@group(0) @binding(0) var<storage, read> masks: array<Instance>;

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) index: u32,
    @location(1) @interpolate(perspective, sample) local: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> VertexOutput {
    let corners = array<vec2f, 6>(vec2f(0, 0), vec2f(1, 0), vec2f(0, 1), vec2f(0, 1), vec2f(1, 0), vec2f(1, 1));
    let mask = masks[index];
    let pixel = mask.bounds.xy + corners[vertex] * mask.bounds.zw;
    var result: VertexOutput;
    result.position = vec4f(pixel / mask.viewport * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    result.index = index;
    result.local = corners[vertex] * mask.bounds.zw;
    return result;
}

fn continuous_rounded_rect_sdf(point: vec2f, half_size: vec2f, radius: f32) -> f32 {
    let c0 = 1.52866495;
    let c1 = -0.528664947;
    let ap = abs(point);
    let r = clamp(radius, 0.0, max(min(half_size.x, half_size.y), 0.0));
    if r <= 0.0 {
        return max(ap.x - half_size.x, ap.y - half_size.y);
    }
    let len = r * c0;
    if half_size.x >= len
        && half_size.y >= len
        && (ap.x <= half_size.x - len || ap.y <= half_size.y - len)
    {
        return max(ap.x - half_size.x, ap.y - half_size.y);
    }
    let wx = select(clamp((len - half_size.x) / (len - r), 0.0, 1.0), 0.0, len == r);
    let wy = select(clamp((len - half_size.y) / (len - r), 0.0, 1.0), 0.0, len == r);
    let extent = len + (r - len) * max(wx, wy);
    let qe = ap - half_size + extent;
    let u = max(vec2f(0.0), (ap - half_size + len) / len);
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

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let mask = masks[in.index];
    let half_size = mask.bounds.zw * 0.5;
    let point = in.local - half_size;
    if mask.ellipse == 1u {
        let p = point / max(half_size, vec2f(0.0001));
        if dot(p, p) > 1.0 { discard; }
    } else if mask.ellipse == 2u {
        var corner = select(2u, 1u, point.y < 0.0);
        if point.x < 0.0 { corner = select(3u, 0u, point.y < 0.0); }
        let radius = mask.radii[corner];
        let len = radius * 1.52866495;
        let ap = abs(point);
        if radius > 0.0
            && !(half_size.x >= len
                && half_size.y >= len
                && (ap.x <= half_size.x - len || ap.y <= half_size.y - len))
            && continuous_rounded_rect_sdf(point, half_size, radius) > 0.0
        {
            discard;
        }
    } else {
        var corner = select(2u, 1u, point.y < 0.0);
        if point.x < 0.0 { corner = select(3u, 0u, point.y < 0.0); }
        let radius = mask.radii[corner];
        if radius > 0.0 {
            let q = max(abs(point) - half_size + radius, vec2f(0)) / radius;
            let exponent = mask.exponents[corner];
            if pow(q.x, exponent) + pow(q.y, exponent) > 1.0 { discard; }
        }
    }
    return vec4f(0);
}
