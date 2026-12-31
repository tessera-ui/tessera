struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

struct SampleUniforms {
    origin: vec2<f32>,
    scale: vec2<f32>,
    uv_origin: vec2<f32>,
    uv_scale: vec2<f32>,
    tint: vec4<f32>,
    tint_mode: u32,
    rotation: f32,
}

@group(0) @binding(0)
var atlas_texture: texture_2d<f32>;

@group(0) @binding(1)
var atlas_sampler: sampler;

@group(0) @binding(2)
var<uniform> uniforms: SampleUniforms;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let positions = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );

    var out: VertexOutput;
    let quad_pos = positions[vertex_index];

    let centered = quad_pos - vec2<f32>(0.5, 0.5);
    let c = cos(uniforms.rotation);
    let s = sin(uniforms.rotation);
    let rotated = vec2<f32>(
        centered.x * c - centered.y * s,
        centered.x * s + centered.y * c
    );
    let pos = rotated + vec2<f32>(0.5, 0.5);

    out.clip_position = vec4<f32>(uniforms.origin + pos * uniforms.scale, 0.0, 1.0);
    out.uv = uniforms.uv_origin + quad_pos * uniforms.uv_scale;
    return out;
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    return select(
        1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055,
        c * 12.92,
        c <= vec3<f32>(0.0031308),
    );
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let sampled = textureSample(atlas_texture, atlas_sampler, in.uv);
    
    // tint_mode == 1u is Solid, 0u is Multiply (default)
    if (uniforms.tint_mode == 1u) {
        let alpha = sampled.a * uniforms.tint.a;
        return vec4<f32>(uniforms.tint.rgb * alpha, alpha);
    } else {
        // Atlas RGB already includes intrinsic coverage; only layer opacity remains.
        return vec4<f32>(sampled.rgb * uniforms.tint.rgb * uniforms.tint.a, sampled.a * uniforms.tint.a);
    }
}

@fragment
fn fs_main_srgb(in: VertexOutput) -> @location(0) vec4<f32> {
    let sampled = textureSample(atlas_texture, atlas_sampler, in.uv);
    if (uniforms.tint_mode == 1u) {
        let alpha = sampled.a * uniforms.tint.a;
        return vec4<f32>(srgb_encode(uniforms.tint.rgb) * alpha, alpha);
    } else {
        let alpha = sampled.a * uniforms.tint.a;
        let straight = sampled.rgb / max(sampled.a, 1e-6);
        return vec4<f32>(srgb_encode(straight * uniforms.tint.rgb) * alpha, alpha);
    }
}
