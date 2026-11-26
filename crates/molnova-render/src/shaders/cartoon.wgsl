// Cartoon / Trace Shader (F6-02 / P5-07)
// 渲染连续带状/箭头/管状蛋白质主链 Cartoon 与 Trace Mesh，支持双面受光与共享深度互掩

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
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.world_pos = in.position;
    out.normal = normalize(in.normal);
    out.color = in.color;
    out.clip_pos = camera.view_proj * vec4<f32>(in.position, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let raw_n = normalize(in.normal);
    let N = select(-raw_n, raw_n, front_facing);
    let V = normalize(camera.camera_pos - in.world_pos);

    // 主平行光源 (Key Light)
    let L1 = normalize(vec3<f32>(0.5, 0.8, 0.6));
    let diff1 = max(dot(N, L1), 0.0);
    let H1 = normalize(L1 + V);
    let spec1 = pow(max(dot(N, H1), 0.0), 32.0);

    // 辅助补光 (Fill Light)
    let L2 = normalize(vec3<f32>(-0.6, -0.3, -0.5));
    let diff2 = max(dot(N, L2), 0.0) * 0.4;

    // 柔和轮廓缘光，增强蛋白丝带层次感与选中高亮辨识度
    let rim = pow(1.0 - max(dot(N, V), 0.0), 3.0) * 0.12;

    let ambient = 0.32;
    let diffuse = diff1 * 0.75 + diff2;
    let specular = spec1 * 0.28 + rim;

    let shaded_rgb = in.color.rgb * (ambient + diffuse) + vec3<f32>(specular);
    return vec4<f32>(clamp(shaded_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), in.color.a);
}
