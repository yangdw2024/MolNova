// Volumetric Isosurface & Transparent Slice Plane Shader (P6-09 / v4.3.3 WBOIT)
// 支持双面半透明 Marching Cubes 等值面（含 McGuire & Bavoil Weighted Blended OIT）与透明传递函数 2D 切片平面渲染

struct CameraUniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    camera_pos: vec3<f32>,
    near: f32,
    far: f32,
    radius_scale: f32,
    _pad1: vec2<f32>,
    style_params: vec4<f32>,
    fog_color_density: vec4<f32>,
    light_dir_and_extra: vec4<f32>,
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

struct WboitFragmentOutput {
    @location(0) accum: vec4<f32>,
    @location(1) reveal: vec4<f32>,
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

fn shade_iso_surface(in: IsoVertexOutput, front_facing: bool) -> vec4<f32> {
    let raw_n = normalize(in.normal);
    let n = select(-raw_n, raw_n, front_facing);

    // 兼容透视与正交投影的精确视线向量
    let is_ortho = camera._pad1.x > 0.5;
    let ortho_v = normalize(vec3<f32>(camera.view[0][2], camera.view[1][2], camera.view[2][2]));
    let v = select(normalize(camera.camera_pos - in.world_pos), ortho_v, is_ortho);

    // 联动主光源方向（camera.light_dir_and_extra.xyz）+ 柔光补光，复刻 VMD EdgyGlass / Glossy 高级玻璃感
    let l1_raw = camera.light_dir_and_extra.xyz;
    let l1 = select(normalize(vec3<f32>(0.45, 0.78, 0.55)), normalize(l1_raw), length(l1_raw) > 0.1);
    let diff1 = max(dot(n, l1), 0.0);
    let h1 = normalize(l1 + v);
    let spec_mul = clamp(camera.style_params.z, 0.15, 1.5);
    let spec_sharp = pow(max(dot(n, h1), 0.0), 108.0) * 0.78 * spec_mul;
    let spec_broad = pow(max(dot(n, h1), 0.0), 26.0) * 0.16 * spec_mul;

    let l2 = normalize(vec3<f32>(-0.62, 0.35, -0.50));
    let diff2 = max(dot(n, l2), 0.0) * 0.22;
    let h2 = normalize(l2 + v);
    let spec2 = pow(max(dot(n, h2), 0.0), 56.0) * 0.22 * spec_mul;
    let amb = clamp(camera.style_params.w, 0.18, 0.42);

    // Physical VMD EdgyGlass + Studio Clearcoat: transparent clear center + saturated BWR rim + crisp specular
    let ndotv = max(dot(n, v), 0.0);
    let fresnel = pow(1.0 - ndotv, 1.9);
    let base_rgb = in.color.rgb * (amb + diff1 * (1.0 - amb * 0.45) + diff2);
    let clearcoat = vec3<f32>(0.99, 0.995, 1.0) * (spec_sharp + spec_broad + spec2 + fresnel * 0.08 * spec_mul);
    let shaded = clamp(base_rgb + clearcoat, vec3<f32>(0.0), vec3<f32>(1.0));

    let base_a = clamp(in.color.a, 0.05, 1.0);
    let alpha = select(clamp(base_a * (0.38 + 0.62 * fresnel), 0.06, 0.94), base_a, base_a > 0.95);
    return vec4<f32>(shaded, alpha);
}

@fragment
fn fs_iso(in: IsoVertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    return shade_iso_surface(in, front_facing);
}

@fragment
fn fs_iso_wboit(in: IsoVertexOutput, @builtin(front_facing) front_facing: bool) -> WboitFragmentOutput {
    let rgba = shade_iso_surface(in, front_facing);
    let a = clamp(rgba.a, 0.01, 0.99);
    // McGuire & Bavoil (2013) depth-weighted order-independent transparency weight
    let z = clamp(in.clip_pos.z, 0.0, 1.0);
    let dz = clamp(1.0 - z * 0.90, 0.08, 1.0);
    let w = clamp(a * max(1e-2, 2.5e3 * dz * dz * dz), 1e-2, 3e3);
    var out: WboitFragmentOutput;
    out.accum = vec4<f32>(rgba.rgb * a * w, a * w);
    out.reveal = vec4<f32>(a, a, a, a);
    return out;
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
