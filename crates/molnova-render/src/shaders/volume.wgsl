// Volumetric Isosurface & Transparent Slice Plane Shader (P6-09)
// 支持双面半透明 Marching Cubes 等值面渲染与透明传递函数 2D 切片平面渲染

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

// -------------------- Isosurface Mesh Pass --------------------

struct IsoVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct IsoVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_iso(in: IsoVertexInput) -> IsoVertexOutput {
    var out: IsoVertexOutput;
    out.world_pos = in.position;
    out.normal = normalize(in.normal);
    out.color = in.color;
    out.clip_pos = camera.view_proj * vec4<f32>(in.position, 1.0);
    return out;
}

@fragment
fn fs_iso(in: IsoVertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let raw_n = normalize(in.normal);
    let n = select(-raw_n, raw_n, front_facing);
    let v = normalize(camera.camera_pos - in.world_pos);

    let l1 = normalize(vec3<f32>(0.5, 0.8, 0.6));
    let diff1 = max(dot(n, l1), 0.0);
    let h1 = normalize(l1 + v);
    let spec1 = pow(max(dot(n, h1), 0.0), 36.0);

    let l2 = normalize(vec3<f32>(-0.6, -0.3, -0.5));
    let diff2 = max(dot(n, l2), 0.0) * 0.35;

    let fresnel = pow(1.0 - max(dot(n, v), 0.0), 2.5);
    let shaded = in.color.rgb * (0.28 + diff1 * 0.72 + diff2) + vec3<f32>(spec1 * 0.32 + fresnel * 0.18);
    let alpha = clamp(in.color.a + fresnel * 0.20, 0.0, 1.0);
    return vec4<f32>(clamp(shaded, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
}

// -------------------- Transparent Slice Plane Pass --------------------

struct SliceUniforms {
    alpha_scale: f32,
    clip_min_val: f32,
    clip_max_val: f32,
    _pad: f32,
};

@group(1) @binding(0)
var slice_tex: texture_2d<f32>;

@group(1) @binding(1)
var slice_sampler: sampler;

@group(1) @binding(2)
var<uniform> slice_params: SliceUniforms;

struct SliceVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

struct SliceVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_slice(in: SliceVertexInput) -> SliceVertexOutput {
    var out: SliceVertexOutput;
    out.uv = in.uv;
    out.clip_pos = camera.view_proj * vec4<f32>(in.position, 1.0);
    return out;
}

@fragment
fn fs_slice(in: SliceVertexOutput) -> @location(0) vec4<f32> {
    let sample_rgba = textureSample(slice_tex, slice_sampler, in.uv);
    let final_alpha = clamp(sample_rgba.a * slice_params.alpha_scale, 0.0, 1.0);
    if final_alpha < 0.01 {
        discard;
    }
    return vec4<f32>(sample_rgba.rgb, final_alpha);
}
