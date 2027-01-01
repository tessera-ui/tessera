// Fused two-level backdrop capture and Kawase downsample for liquid glass.
//
// Each 16x16 workgroup computes a 20x20 padded tile of `destination` (mip n), writes its 16x16
// interior directly to `destination`, stores the tile in packed workgroup memory, and then
// downsamples the 8x8 interior of `destination2` (mip n + 1) without a global memory round-trip.

struct BackdropParams {
    // Region origin in pixels from the bottom-left corner, region size in capture texels.
    region: vec4<i32>,
    // Offset of the capture inside level 0, target height in pixels, unused.
    capture: vec4<i32>,
    // Scene texture origin in target pixels, unused.
    scene: vec4<i32>,
    // Source level origin in the atlas (xy), destination2 size (zw).
    levels: vec4<i32>,
    // Source level size (xy), destination1 size (zw).
    sizes: vec4<i32>,
};

@group(0) @binding(0) var<uniform> backdrop: BackdropParams;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var destination: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var destination2: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var source_sampler: sampler;

var<workgroup> tile: array<u32, 400>;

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

fn sample_base(texel: vec2<i32>, raw_srgb: bool) -> vec4<f32> {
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
            return sampled;
        }
        return vec4(srgb_encode(sampled.rgb), sampled.a);
    }
    return (scene_pixel_impl(block, raw_srgb)
        + scene_pixel_impl(block + vec2(1, 0), raw_srgb)
        + scene_pixel_impl(block + vec2(0, 1), raw_srgb)
        + scene_pixel_impl(block + vec2(1, 1), raw_srgb))
        * 0.25;
}

fn sample_kawase(texel: vec2<i32>) -> vec4<f32> {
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
    return (c0 + c1 + c2 + c3 + c4) * 0.2;
}

fn sample_tile(world_coord: vec2<f32>, tile_origin: vec2<i32>, dst1_size: vec2<i32>) -> vec4<f32> {
    let clamped = clamp(world_coord, vec2(0.5), vec2<f32>(dst1_size) - vec2(0.5));
    let tile_f = clamped - vec2<f32>(tile_origin) + vec2(1.5);
    let i0 = clamp(vec2<i32>(floor(tile_f)), vec2(0), vec2(19));
    let i1 = min(i0 + vec2(1), vec2(19));
    let frac = clamp(tile_f - vec2<f32>(i0), vec2(0.0), vec2(1.0));
    let c00 = unpack4x8unorm(tile[u32(i0.y) * 20u + u32(i0.x)]);
    let c10 = unpack4x8unorm(tile[u32(i0.y) * 20u + u32(i1.x)]);
    let c01 = unpack4x8unorm(tile[u32(i1.y) * 20u + u32(i0.x)]);
    let c11 = unpack4x8unorm(tile[u32(i1.y) * 20u + u32(i1.x)]);
    return mix(mix(c00, c10, frac.x), mix(c01, c11, frac.x), frac.y);
}

fn write_level2(wg_id: vec3<u32>, local_id: vec3<u32>, tile_origin: vec2<i32>, dst1_size: vec2<i32>) {
    let dst2_size = backdrop.levels.zw;
    if local_id.x < 8u && local_id.y < 8u {
        let p2 = vec2<i32>(wg_id.xy * 8u + local_id.xy);
        if all(p2 < dst2_size) {
            let center = vec2<f32>(2 * p2) + vec2(1.0);
            let d = vec2(1.75, 1.75);
            let c0 = sample_tile(center, tile_origin, dst1_size);
            let c1 = sample_tile(center + vec2(-d.x, -d.y), tile_origin, dst1_size);
            let c2 = sample_tile(center + vec2( d.x, -d.y), tile_origin, dst1_size);
            let c3 = sample_tile(center + vec2(-d.x,  d.y), tile_origin, dst1_size);
            let c4 = sample_tile(center + vec2( d.x,  d.y), tile_origin, dst1_size);
            textureStore(destination2, p2, (c0 + c1 + c2 + c3 + c4) * 0.2);
        }
    }
}

fn cs_base_2_impl(wg_id: vec3<u32>, local_id: vec3<u32>, local_index: u32, raw_srgb: bool) {
    let tile_origin = vec2<i32>(wg_id.xy * 16u);
    let dst1_size = backdrop.sizes.zw;
    let max_p1 = dst1_size - vec2(1);
    for (var idx = local_index; idx < 400u; idx += 256u) {
        let tx = i32(idx % 20u);
        let ty = i32(idx / 20u);
        let p1 = tile_origin + vec2(tx - 2, ty - 2);
        let clamped_p1 = clamp(p1, vec2(0), max_p1);
        let val = sample_base(clamped_p1, raw_srgb);
        tile[idx] = pack4x8unorm(val);
        if tx >= 2 && tx < 18 && ty >= 2 && ty < 18 && all(p1 < dst1_size) {
            textureStore(destination, p1, val);
        }
    }
    workgroupBarrier();
    write_level2(wg_id, local_id, tile_origin, dst1_size);
}

@compute @workgroup_size(16, 16)
fn cs_base_2(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    cs_base_2_impl(wg_id, local_id, local_index, false);
}

@compute @workgroup_size(16, 16)
fn cs_base_2_srgb(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    cs_base_2_impl(wg_id, local_id, local_index, true);
}

@compute @workgroup_size(16, 16)
fn cs_downsample_2(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let tile_origin = vec2<i32>(wg_id.xy * 16u);
    let dst1_size = backdrop.sizes.zw;
    let max_p1 = dst1_size - vec2(1);
    for (var idx = local_index; idx < 400u; idx += 256u) {
        let tx = i32(idx % 20u);
        let ty = i32(idx / 20u);
        let p1 = tile_origin + vec2(tx - 2, ty - 2);
        let clamped_p1 = clamp(p1, vec2(0), max_p1);
        let val = sample_kawase(clamped_p1);
        tile[idx] = pack4x8unorm(val);
        if tx >= 2 && tx < 18 && ty >= 2 && ty < 18 && all(p1 < dst1_size) {
            textureStore(destination, p1, val);
        }
    }
    workgroupBarrier();
    write_level2(wg_id, local_id, tile_origin, dst1_size);
}
