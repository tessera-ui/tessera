struct Uniforms {
    rect: vec4<f32>,
    viewport_scene: vec4<f32>,
    color: vec4<f32>,
    bounds: vec4<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var backdrop: texture_2d<f32>;
@group(1) @binding(0) var coverage: texture_2d<f32>;
@group(1) @binding(1) var intrinsic_color: texture_2d<f32>;
@group(1) @binding(2) var<storage, read> tint_bounds: array<vec4<f32>>;

fn encode(value: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(value, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, value * 12.92, value <= vec3(0.0031308));
}

fn decode(value: vec3<f32>) -> vec3<f32> {
    return select(pow((value + 0.055) / 1.055, vec3(2.4)), value / 12.92, value <= vec3(0.04045));
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0));
    let window = uniforms.rect.xy + corners[index] * uniforms.rect.zw;
    let ndc = window / uniforms.viewport_scene.xy * 2.0 - 1.0;
    return vec4(ndc.x, -ndc.y, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    if any(position.xy < uniforms.bounds.xy) || any(position.xy >= uniforms.bounds.xy + uniforms.bounds.zw) { discard; }
    let pixel = vec2<i32>(floor(position.xy - uniforms.rect.xy));
    let mask = textureLoad(coverage, pixel, 0).r;
    let intrinsic = textureLoad(intrinsic_color, pixel, 0);
    let alpha = (mask + intrinsic.a) * uniforms.color.a;
    if alpha == 0.0 { discard; }
    let scene_pixel = vec2<i32>(floor(position.xy - uniforms.viewport_scene.zw));
    let background = textureLoad(backdrop, scene_pixel, 0);
    var ink = uniforms.color.rgb;
    for (var index = 0u; index < arrayLength(&tint_bounds); index++) {
        let bounds = tint_bounds[index];
        if all(position.xy >= bounds.xy) && all(position.xy < bounds.zw) {
            ink = uniforms.tint.rgb;
            break;
        }
    }
    let foreground = (encode(ink) * mask + intrinsic.rgb) * uniforms.color.a;
    let background_color = encode(background.rgb / max(background.a, 0.000001));
    let output_alpha = background.a + alpha * (1.0 - background.a);
    let color = (foreground + background_color * background.a * (1.0 - alpha)) / output_alpha;
    return vec4(decode(color) * output_alpha, output_alpha);
}

@fragment
fn fs_main_srgb(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    if any(position.xy < uniforms.bounds.xy) || any(position.xy >= uniforms.bounds.xy + uniforms.bounds.zw) { discard; }
    let pixel = vec2<i32>(floor(position.xy - uniforms.rect.xy));
    let mask = textureLoad(coverage, pixel, 0).r;
    let intrinsic = textureLoad(intrinsic_color, pixel, 0);
    let alpha = (mask + intrinsic.a) * uniforms.color.a;
    if alpha == 0.0 { discard; }
    var ink = uniforms.color.rgb;
    for (var index = 0u; index < arrayLength(&tint_bounds); index++) {
        let bounds = tint_bounds[index];
        if all(position.xy >= bounds.xy) && all(position.xy < bounds.zw) {
            ink = uniforms.tint.rgb;
            break;
        }
    }
    return vec4((encode(ink) * mask + intrinsic.rgb) * uniforms.color.a, alpha);
}

struct AtlasInstance {
    rect: vec4<f32>,
    viewport_scene: vec4<f32>,
    color: vec4<f32>,
    bounds: vec4<f32>,
    atlas_origin: vec4<f32>,
};

@group(0) @binding(0) var<storage, read> atlas_instances: array<AtlasInstance>;
@group(0) @binding(1) var atlas_backdrop: texture_2d<f32>;
@group(0) @binding(2) var coverage_atlas: texture_2d<f32>;

struct AtlasVertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) scene_atlas: vec4<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) bounds: vec4<f32>,
};

@vertex
fn vs_atlas(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> AtlasVertexOut {
    let corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0),
        vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0),
    );
    let u = atlas_instances[instance];
    let window = u.rect.xy + corners[index] * u.rect.zw;
    let ndc = window / u.viewport_scene.xy * 2.0 - 1.0;
    return AtlasVertexOut(
        vec4(ndc.x, -ndc.y, 0.0, 1.0),
        u.rect,
        vec4(u.viewport_scene.z, u.viewport_scene.w, u.atlas_origin.x, u.atlas_origin.y),
        u.color,
        u.bounds,
    );
}

@fragment
fn fs_atlas(in: AtlasVertexOut) -> @location(0) vec4<f32> {
    let position = in.position;
    if any(position.xy < in.bounds.xy) || any(position.xy >= in.bounds.xy + in.bounds.zw) {
        discard;
    }
    let pixel = vec2<i32>(floor(position.xy - in.rect.xy));
    if any(pixel < vec2(0)) || any(pixel >= vec2<i32>(in.rect.zw)) {
        discard;
    }
    let atlas_pixel = vec2<i32>(in.scene_atlas.zw) + pixel;
    let mask = textureLoad(coverage_atlas, atlas_pixel, 0).r;
    let alpha = mask * in.color.a;
    if alpha == 0.0 {
        discard;
    }
    if alpha >= 1.0 {
        return vec4(in.color.rgb, 1.0);
    }
    let scene_pixel = vec2<i32>(floor(position.xy - in.scene_atlas.xy));
    let background = textureLoad(atlas_backdrop, scene_pixel, 0);
    let foreground = encode(in.color.rgb) * alpha;
    let background_color = encode(background.rgb / max(background.a, 0.000001));
    let output_alpha = background.a + alpha * (1.0 - background.a);
    let color = (foreground + background_color * background.a * (1.0 - alpha)) / output_alpha;
    return vec4(decode(color) * output_alpha, output_alpha);
}

@fragment
fn fs_atlas_srgb(in: AtlasVertexOut) -> @location(0) vec4<f32> {
    let position = in.position;
    if any(position.xy < in.bounds.xy) || any(position.xy >= in.bounds.xy + in.bounds.zw) {
        discard;
    }
    let pixel = vec2<i32>(floor(position.xy - in.rect.xy));
    if any(pixel < vec2(0)) || any(pixel >= vec2<i32>(in.rect.zw)) {
        discard;
    }
    let atlas_pixel = vec2<i32>(in.scene_atlas.zw) + pixel;
    let mask = textureLoad(coverage_atlas, atlas_pixel, 0).r;
    let alpha = mask * in.color.a;
    if alpha == 0.0 {
        discard;
    }
    return vec4(encode(in.color.rgb) * alpha, alpha);
}
