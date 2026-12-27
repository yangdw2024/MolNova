// SSAO (Screen Space Ambient Occlusion) Shader (F6-02 / P5-08)
// 基于真实 Ray-Sphere / Cylinder / Cartoon 深度 G-Buffer 重建观察空间法线与接触遮蔽：
// - 背景深度 (>= 0.9999) 直接透传原色，采样跳过背景像素，杜绝边缘黑圈
// - 屏幕导数法线做相机朝向归一化与轮廓跳跃保护，消除旋转拖影与硬边伪影
// - 支持可配置 1..=16 半球采样核与逐像素确定性切空间旋转去带化

struct SsaoUniforms {
    proj: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    kernel: array<vec4<f32>, 16>,
    radius: f32,
    bias: f32,
    intensity: f32,
    enabled: f32, // 1.0 = 开启, 0.0 = 关闭
    screen_size: vec2<f32>,
    sample_count: u32,
    _pad: u32,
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

@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(in_vertex_index & 1u) * 4 - 1);
    let y = f32(i32(in_vertex_index & 2u) * 2 - 1);
    out.clip_pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

fn reconstruct_view_pos(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc_x = uv.x * 2.0 - 1.0;
    let ndc_y = (1.0 - uv.y) * 2.0 - 1.0;
    let clip = vec4<f32>(ndc_x, ndc_y, depth, 1.0);
    let view_pos_h = ssao_u.inv_proj * clip;
    return view_pos_h.xyz / max(abs(view_pos_h.w), 1e-6);
}

// 确定性逐像素旋转角（消除固定核方向引起的旋转条纹/带状伪影）
fn pixel_rotation_angle(frag_xy: vec2<f32>) -> f32 {
    let h = fract(sin(dot(floor(frag_xy), vec2<f32>(12.9898, 78.233))) * 43758.5453);
    return h * 6.2831853;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(t_color, s_linear, in.uv);

    // 若 SSAO 被禁用或低端 GPU 自动降级，直接原样透传色彩
    if (ssao_u.enabled < 0.5) {
        return color;
    }

    let depth = textureSample(t_depth, s_linear, in.uv);
    // 背景区域 (深度接近 1.0 或透明底 Alpha 接近 0) 直接透传，杜绝物体外轮廓黑圈与透明底污染
    if (depth >= 0.9999 || color.a <= 0.001) {
        return color;
    }

    let view_pos = reconstruct_view_pos(in.uv, depth);

    // 利用观察空间屏幕导数重构表面法线，并对深度跳变/轮廓边做保护
    let dpdx_v = dpdx(view_pos);
    let dpdy_v = dpdy(view_pos);
    var normal = vec3<f32>(0.0, 0.0, 1.0);
    let max_step = ssao_u.radius * 2.0;
    if (length(dpdx_v) < max_step && length(dpdy_v) < max_step) {
        let raw_n = cross(dpdx_v, dpdy_v);
        let n_len = length(raw_n);
        if (n_len > 1e-5) {
            normal = raw_n / n_len;
            // 右手视图空间相机位于原点朝向 -Z，可见表面法线应朝向 +Z
            if (normal.z < 0.0) {
                normal = -normal;
            }
        }
    }

    // 围绕法线构建逐像素旋转的切空间正交基 TBN
    let angle = pixel_rotation_angle(in.clip_pos.xy);
    let rand_vec = normalize(vec3<f32>(cos(angle), sin(angle), 0.0));
    let tangent_raw = rand_vec - normal * dot(rand_vec, normal);
    let tangent = select(
        vec3<f32>(1.0, 0.0, 0.0),
        normalize(tangent_raw),
        length(tangent_raw) > 1e-4,
    );
    let bitangent = normalize(cross(normal, tangent));

    let count = clamp(ssao_u.sample_count, 1u, 16u);
    var occlusion: f32 = 0.0;

    for (var i: u32 = 0u; i < 16u; i = i + 1u) {
        if (i >= count) {
            break;
        }
        let k = ssao_u.kernel[i].xyz;
        let sample_dir = tangent * k.x + bitangent * k.y + normal * abs(k.z);
        let sample_view = view_pos + sample_dir * ssao_u.radius;

        let sample_clip = ssao_u.proj * vec4<f32>(sample_view, 1.0);
        if (sample_clip.w <= 1e-5) {
            continue;
        }
        let sample_ndc = sample_clip.xy / sample_clip.w;
        let sample_uv = vec2<f32>((sample_ndc.x + 1.0) * 0.5, (1.0 - sample_ndc.y) * 0.5);

        if (sample_uv.x >= 0.0 && sample_uv.x <= 1.0 && sample_uv.y >= 0.0 && sample_uv.y <= 1.0) {
            let sample_depth = textureSample(t_depth, s_linear, sample_uv);
            // 跳过背景像素，防止前景球体轮廓产生黑色光晕
            if (sample_depth >= 0.9999) {
                continue;
            }
            let sample_reconstructed = reconstruct_view_pos(sample_uv, sample_depth);
            let depth_diff = abs(view_pos.z - sample_reconstructed.z);

            // 深度不连续性截断与平滑距离衰减
            if (depth_diff < ssao_u.radius * 2.5) {
                let range_check = smoothstep(0.0, 1.0, ssao_u.radius / max(depth_diff, 1e-4));
                if (sample_reconstructed.z >= sample_view.z + ssao_u.bias) {
                    occlusion = occlusion + range_check;
                }
            }
        }
    }

    let ao_factor = clamp(1.0 - (occlusion / f32(count)) * ssao_u.intensity, 0.25, 1.0);
    return vec4<f32>(color.rgb * ao_factor, color.a);
}
