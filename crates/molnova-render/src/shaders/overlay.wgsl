// MolNova Measurement Overlay Shader (overlay.wgsl) - P3-08
//
// 用于绘制距离虚线段、键角扇形弧线与二面角辅助线叠加层。
// 严格共享 CameraUniforms，使测量线段与标签锚点实时跟随相机旋转、平移与缩放。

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

struct OverlayVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) dash_distance: f32,
};

struct OverlayVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) dash_distance: f32,
};

@vertex
fn vs_overlay(in: OverlayVertexInput) -> OverlayVertexOutput {
    var out: OverlayVertexOutput;
    var clip = camera.view_proj * vec4<f32>(in.position, 1.0);
    // 轻微深度偏移避免与原子球/键圆柱发生 Z-fighting
    clip.z = max(clip.z - 0.0005 * clip.w, 0.0);
    out.clip_pos = clip;
    out.color = in.color;
    out.dash_distance = in.dash_distance;
    return out;
}

@fragment
fn fs_overlay(in: OverlayVertexOutput) -> @location(0) vec4<f32> {
    // 若 dash_distance >= 0，按世界空间虚线周期绘制清晰测量虚线
    if (in.dash_distance >= 0.0) {
        let cycle = fract(in.dash_distance * 2.5);
        if (cycle > 0.65) {
            discard;
        }
    }
    return in.color;
}
