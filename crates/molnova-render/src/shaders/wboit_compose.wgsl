// Weighted Blended Order-Independent Transparency (McGuire & Bavoil 2013) Composite Pass
// Combines Rgba16Float weighted color accumulation and Rgba8Unorm multiplicative revealage
// onto either interactive swapchain targets or offscreen transparent/opaque publication targets.

@group(0) @binding(0)
var wboit_accum_tex: texture_2d<f32>;

@group(0) @binding(1)
var wboit_reveal_tex: texture_2d<f32>;

@vertex
fn vs_wboit_compose(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid & 2u) * 2 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_wboit_compose(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(i32(frag_pos.x), i32(frag_pos.y));
    let reveal = clamp(textureLoad(wboit_reveal_tex, px, 0).r, 0.0, 1.0);
    let alpha_trans = clamp(1.0 - reveal, 0.0, 1.0);
    if (alpha_trans < 1e-4) {
        discard;
    }
    let accum = textureLoad(wboit_accum_tex, px, 0);
    let c_avg = clamp(accum.rgb / max(accum.a, 1e-5), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(c_avg, alpha_trans);
}
