// MolNova Points Shader (points.wgsl)
//
// 纯点渲染管线：以屏幕对齐四边形广告牌（Billboard Quad）绘制平滑反走样点，并写入几何深度。

struct CameraUniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    camera_pos: vec3<f32>,
    near: f32,
    far: f32,
    radius_scale: f32,
    _pad1: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniforms;

struct VertexInput {
    @builtin(vertex_index) vertex_idx: u32,
    @location(0) center: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip_depth: f32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;

    // 广告牌四边形 6 个顶点局部坐标 [-1, 1]
    var corner = vec2<f32>(0.0, 0.0);
    switch (in.vertex_idx) {
        case 0u: { corner = vec2<f32>(-1.0, -1.0); }
        case 1u: { corner = vec2<f32>( 1.0, -1.0); }
        case 2u: { corner = vec2<f32>( 1.0,  1.0); }
        case 3u: { corner = vec2<f32>(-1.0, -1.0); }
        case 4u: { corner = vec2<f32>( 1.0,  1.0); }
        default: { corner = vec2<f32>(-1.0,  1.0); }
    }

    let center_clip = camera.view_proj * vec4<f32>(in.center, 1.0);
    // 点大小（固定世界半径 0.25 埃，或通过投影自适应）
    let point_size = max(in.radius * 0.18, 0.22);

    // 沿相机右方向与上方向展开
    let cam_right = vec3<f32>(camera.view[0][0], camera.view[1][0], camera.view[2][0]);
    let cam_up = vec3<f32>(camera.view[0][1], camera.view[1][1], camera.view[2][1]);
    let world_pos = in.center + (cam_right * corner.x + cam_up * corner.y) * point_size;

    let clip = camera.view_proj * vec4<f32>(world_pos, 1.0);
    out.clip_pos = clip;
    out.uv = corner;
    out.color = in.color;
    out.clip_depth = clip.z / max(clip.w, 1e-6);

    return out;
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VertexOutput) -> FragmentOutput {
    let r2 = dot(in.uv, in.uv);
    if (r2 > 1.0) {
        discard;
    }

    // 边缘平滑与中心高亮
    let alpha = 1.0 - smoothstep(0.8, 1.0, r2);
    let final_color = vec4<f32>(in.color.rgb * (1.2 - 0.3 * r2), in.color.a * alpha);

    var out: FragmentOutput;
    out.color = final_color;
    out.depth = in.clip_depth;
    return out;
}
