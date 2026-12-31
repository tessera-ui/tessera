// Full-resolution sRGB copy for the pressed liquid lens region (half-float target).

struct BackdropParams {
    // Region origin in top-down target pixels.
    region: vec4<i32>,
    capture: vec4<i32>,
    // Scene texture origin in target pixels.
    scene: vec4<i32>,
    levels: vec4<i32>,
    // Destination size in zw.
    sizes: vec4<i32>,
};

@group(0) @binding(0) var<uniform> backdrop: BackdropParams;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var destination: texture_storage_2d<rgba16float, write>;

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

// Full-resolution copy of a region given by its top-left target pixel (`region.xy`) and size
// (`sizes.zw`), stored with rows from the bottom up.
fn cs_copy_impl(id: vec3<u32>, raw_srgb: bool) {
    let texel = vec2<i32>(id.xy);
    if any(texel >= backdrop.sizes.zw) {
        return;
    }
    let pixel = vec2(backdrop.region.x + texel.x, backdrop.region.y + backdrop.sizes.w - 1 - texel.y)
        - backdrop.scene.xy;
    let size = vec2<i32>(textureDimensions(source));
    let stored = textureLoad(source, clamp(pixel, vec2(0), size - 1), 0);
    if raw_srgb {
        textureStore(destination, texel, stored);
    } else {
        textureStore(destination, texel, vec4(srgb_encode(stored.rgb), stored.a));
    }
}

@compute @workgroup_size(8, 8)
fn cs_copy(@builtin(global_invocation_id) id: vec3<u32>) {
    cs_copy_impl(id, false);
}

@compute @workgroup_size(8, 8)
fn cs_copy_srgb(@builtin(global_invocation_id) id: vec3<u32>) {
    cs_copy_impl(id, true);
}
