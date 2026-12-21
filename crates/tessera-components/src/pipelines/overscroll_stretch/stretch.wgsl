struct StretchUniforms {
    rect_uv_bounds: vec4<f32>,
    scene_uv: vec4<f32>,
    scene_size_px: vec2<f32>,
    stretch: vec2<f32>,
    params: vec4<f32>,
};

struct StretchInstances {
    instances: array<StretchUniforms>,
}

@group(0) @binding(0) var<storage, read> uniforms: StretchInstances;
@group(0) @binding(1) var t_diffuse: texture_2d<f32>;
@group(0) @binding(2) var s_diffuse: sampler;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) instance_index: u32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    let instance = uniforms.instances[instance_index];
    let rect_uv_min = instance.rect_uv_bounds.xy;
    let rect_uv_max = instance.rect_uv_bounds.zw;

    let local_uvs = array<vec2<f32>, 4>(
        vec2(0.0, 0.0),
        vec2(0.0, 1.0),
        vec2(1.0, 1.0),
        vec2(1.0, 0.0),
    );
    let indices = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let local_uv = local_uvs[indices[vertex_index]];
    let global_uv = rect_uv_min + local_uv * (rect_uv_max - rect_uv_min);
    let clip_pos = vec2<f32>(
        global_uv.x * 2.0 - 1.0,
        -(global_uv.y * 2.0 - 1.0),
    );

    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_pos, 0.0, 1.0);
    out.uv = local_uv;
    out.instance_index = instance_index;
    return out;
}

fn warp_axis(coord: f32, stretch: f32) -> f32 {
    if stretch >= 0.0 {
        let one_minus = 1.0 - coord;
        return coord * (1.0 - stretch * one_minus * one_minus);
    } else {
        let mag = -stretch;
        return coord + mag * coord * coord * (1.0 - coord);
    }
}

fn scene_sample_uv(instance: StretchUniforms, window_uv: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(t_diffuse));
    return clamp(
        window_uv * instance.scene_uv.xy + instance.scene_uv.zw,
        vec2(0.5) / size,
        max(instance.scene_size_px - vec2(0.5), vec2(0.5)) / size,
    );
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let instance = uniforms.instances[in.instance_index];
    let warped_local = vec2<f32>(
        warp_axis(in.uv.x, instance.stretch.x),
        warp_axis(in.uv.y, instance.stretch.y),
    );
    let rect_uv_min = instance.rect_uv_bounds.xy;
    let rect_uv_max = instance.rect_uv_bounds.zw;
    let window_uv = rect_uv_min + warped_local * (rect_uv_max - rect_uv_min);
    let sampled = textureSampleLevel(t_diffuse, s_diffuse, scene_sample_uv(instance, window_uv), 0.0);
    return vec4<f32>(sampled.rgb, sampled.a * instance.params.x);
}
