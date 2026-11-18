// SSAO (Screen Space Ambient Occlusion) Shader (F6-02)
// 屏幕空间环境光遮蔽后处理：基于场景深度重构法线与接触阴影

struct SsaoUniforms {
    proj: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    kernel: array<vec4<f32>, 16>,
    radius: f32,
    bias: f32,
    intensity: f32,
    enabled: f32, // 1.0 = 开启, 0.0 = 关闭
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> ssao_u: SsaoUniforms;

@group(0) @binding(1)
var t_color: texture_2d<f32>;

@group(0) @binding(2)
var t_depth: texture_depth_2d;

@group(0) @binding(3)
var s_linear: sampler;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// 全屏大三角形生成
@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(in_vertex_index & 1u) * 4 - 1);
    let y = f32(i32(in_vertex_index & 2u) * 2 - 1);
    out.clip_pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

// 从屏幕 UV 与深度重构观察空间三维坐标
fn reconstruct_view_pos(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc_x = uv.x * 2.0 - 1.0;
    let ndc_y = (1.0 - uv.y) * 2.0 - 1.0;
    let clip = vec4<f32>(ndc_x, ndc_y, depth, 1.0);
    let view_pos_h = ssao_u.inv_proj * clip;
    return view_pos_h.xyz / max(view_pos_h.w, 1e-6);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(t_color, s_linear, in.uv);

    // 若 SSAO 被禁用或降级，直接原样透传色彩
    if (ssao_u.enabled < 0.5) {
        return color;
    }

    let depth = textureSample(t_depth, s_linear, in.uv);
    // 背景区域 (深接近 1.0) 不参与遮蔽
    if (depth >= 0.9999) {
        return color;
    }

    let view_pos = reconstruct_view_pos(in.uv, depth);

    // 利用观察空间屏幕导数重构表面法线
    let dpdx = dpdx(view_pos);
    let dpdy = dpdy(view_pos);
    var normal = normalize(cross(dpdx, dpdy));
    if (length(normal) < 0.1) {
        normal = vec3<f32>(0.0, 0.0, 1.0);
    }

    var occlusion: f32 = 0.0;
    let kernel_size: i32 = 16;

    for (var i = 0; i < 16; i = i + 1) {
        var sample_dir = ssao_u.kernel[i].xyz;
        // 保证采样向量位于朝向法线的半球内
        if (dot(sample_dir, normal) < 0.0) {
            sample_dir = -sample_dir;
        }

        let sample_view = view_pos + sample_dir * ssao_u.radius;

        // 投影到裁剪空间并转换至 UV
        let sample_clip = ssao_u.proj * vec4<f32>(sample_view, 1.0);
        let sample_ndc = sample_clip.xy / max(sample_clip.w, 1e-6);
        let sample_uv = vec2<f32>((sample_ndc.x + 1.0) * 0.5, (1.0 - sample_ndc.y) * 0.5);

        if (sample_uv.x >= 0.0 && sample_uv.x <= 1.0 && sample_uv.y >= 0.0 && sample_uv.y <= 1.0) {
            let sample_depth = textureSample(t_depth, s_linear, sample_uv);
            let sample_reconstructed = reconstruct_view_pos(sample_uv, sample_depth);

            let range_check = smoothstep(0.0, 1.0, ssao_u.radius / max(abs(view_pos.z - sample_reconstructed.z), 1e-4));
            if (sample_reconstructed.z >= sample_view.z + ssao_u.bias) {
                occlusion = occlusion + range_check;
            }
        }
    }

    let ao_factor = clamp(1.0 - (occlusion / f32(kernel_size)) * ssao_u.intensity, 0.15, 1.0);
    return vec4<f32>(color.rgb * ao_factor, color.a);
}
