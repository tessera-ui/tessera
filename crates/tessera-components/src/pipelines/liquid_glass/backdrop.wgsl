// Backdrop capture and blur chain for liquid glass.
//
// All coordinates use y pointing up from the bottom edge of the render target. Each pass writes
// one level into a scratch texture that is then copied into the chain atlas.

struct BackdropParams {
    // Region origin in pixels from the bottom-left corner, region size in capture texels.
    region: vec4<i32>,
    // Offset of the capture inside level 0, target height in pixels, unused.
    capture: vec4<i32>,
    // Scene texture origin in target pixels, unused.
    scene: vec4<i32>,
    // Source level origin in the atlas, unused.
    levels: vec4<i32>,
    // Source level size, destination level size.
    sizes: vec4<i32>,
};

@group(0) @binding(0) var<uniform> backdrop: BackdropParams;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var destination: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var source_sampler: sampler;

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

fn mirror(i: i32, size: i32) -> i32 {
    var j = i;
    if j < 0 {
        j = -j;
    }
    if j > size - 1 {
        j = 2 * (size - 1) - j;
    }
    return clamp(j, 0, size - 1);
}

fn scene_pixel_impl(from_bottom: vec2<i32>, raw_srgb: bool) -> vec4<f32> {
    let height = backdrop.capture.z;
    let pixel = vec2(from_bottom.x, height - 1 - from_bottom.y) - backdrop.scene.xy;
    let size = vec2<i32>(textureDimensions(source));
    let stored = textureLoad(source, clamp(pixel, vec2(0), size - 1), 0);
    if raw_srgb {
        return stored;
    }
    return vec4(srgb_encode(stored.rgb), stored.a);
}

fn cs_base_impl(id: vec3<u32>, raw_srgb: bool) {
    let texel = vec2<i32>(id.xy);
    if any(texel >= backdrop.sizes.zw) {
        return;
    }
    let rel = texel - backdrop.capture.xy;
    let capture = vec2(
        mirror(rel.x, backdrop.region.z),
        mirror(rel.y, backdrop.region.w),
    );
    let block = backdrop.region.xy + 2 * capture;
    let block_px = vec2(block.x, backdrop.capture.z - 2 - block.y) - backdrop.scene.xy;
    let src_size = vec2<i32>(textureDimensions(source));
    if all(block_px >= vec2(0)) && all(block_px + vec2(1) < src_size) {
        let uv = (vec2<f32>(block_px) + vec2(1.0)) / vec2<f32>(src_size);
        let sampled = textureSampleLevel(source, source_sampler, uv, 0.0);
        if raw_srgb {
            textureStore(destination, texel, sampled);
        } else {
            textureStore(destination, texel, vec4(srgb_encode(sampled.rgb), sampled.a));
        }
        return;
    }
    let colour = (scene_pixel_impl(block, raw_srgb)
        + scene_pixel_impl(block + vec2(1, 0), raw_srgb)
        + scene_pixel_impl(block + vec2(0, 1), raw_srgb)
        + scene_pixel_impl(block + vec2(1, 1), raw_srgb))
        * 0.25;
    textureStore(destination, texel, colour);
}

// Level 0: the capture with mirror addressing over the region.
@compute @workgroup_size(8, 8)
fn cs_base(@builtin(global_invocation_id) id: vec3<u32>) {
    cs_base_impl(id, false);
}

// Level 0 for raw sRGB (non-sRGB alias view) scene snapshots: skips srgb_encode.
@compute @workgroup_size(8, 8)
fn cs_base_srgb(@builtin(global_invocation_id) id: vec3<u32>) {
    cs_base_impl(id, true);
}

// Level n > 0: branchless 5-tap hardware-bilinear Kawase downsample from level n - 1.
@compute @workgroup_size(8, 8)
fn cs_downsample(@builtin(global_invocation_id) id: vec3<u32>) {
    let texel = vec2<i32>(id.xy);
    if any(texel >= backdrop.sizes.zw) {
        return;
    }
    let inv_src_tex = vec2(1.0) / vec2<f32>(textureDimensions(source));
    let src_origin = vec2<f32>(backdrop.levels.xy);
    let min_uv = src_origin + vec2(0.5);
    let max_uv = src_origin + vec2<f32>(backdrop.sizes.xy) - vec2(0.5);
    let center = src_origin + vec2<f32>(2 * texel) + vec2(1.0);
    let d = vec2(1.75, 1.75);
    let c0 = textureSampleLevel(source, source_sampler, clamp(center, min_uv, max_uv) * inv_src_tex, 0.0);
    let c1 = textureSampleLevel(source, source_sampler, clamp(center + vec2(-d.x, -d.y), min_uv, max_uv) * inv_src_tex, 0.0);
    let c2 = textureSampleLevel(source, source_sampler, clamp(center + vec2( d.x, -d.y), min_uv, max_uv) * inv_src_tex, 0.0);
    let c3 = textureSampleLevel(source, source_sampler, clamp(center + vec2(-d.x,  d.y), min_uv, max_uv) * inv_src_tex, 0.0);
    let c4 = textureSampleLevel(source, source_sampler, clamp(center + vec2( d.x,  d.y), min_uv, max_uv) * inv_src_tex, 0.0);
    textureStore(destination, texel, (c0 + c1 + c2 + c3 + c4) * 0.2);
}
