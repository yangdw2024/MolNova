// MolNova Bonds Shader (bonds.wgsl)
//
// 1. Ray-Casting Impostor Cylinder 管线：以定向广告牌绘制精确 3D 圆柱体并写入数学深度
// 2. Line 顶点与片元管线：绘制可信线框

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

struct CylinderInstance {
    @builtin(vertex_index) vertex_idx: u32,
    @location(0) p0: vec3<f32>,
    @location(1) radius: f32,
    @location(2) p1: vec3<f32>,
    @location(3) flags: u32,
    @location(4) color0: vec4<f32>,
    @location(5) color1: vec4<f32>,
};

struct CylinderVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) p0: vec3<f32>,
    @location(2) p1: vec3<f32>,
    @location(3) @interpolate(flat) radius: f32,
    @location(4) @interpolate(flat) flags: u32,
    @location(5) color0: vec4<f32>,
    @location(6) color1: vec4<f32>,
};

@vertex
fn vs_cylinder(in: CylinderInstance) -> CylinderVertexOutput {
    var out: CylinderVertexOutput;

    let axis = in.p1 - in.p0;
    let len = length(axis);
    var dir = vec3<f32>(0.0, 1.0, 0.0);
    if (len > 1e-4) {
        dir = axis / len;
    }

    // 计算视线方向并得到圆柱侧向展开向量
    let mid = (in.p0 + in.p1) * 0.5;
    let view_dir = normalize(mid - camera.camera_pos);
    var side = cross(dir, view_dir);
    if (length(side) < 1e-4) {
        side = cross(dir, vec3<f32>(0.0, 1.0, 0.0));
        if (length(side) < 1e-4) {
            side = cross(dir, vec3<f32>(1.0, 0.0, 0.0));
        }
    }
    side = normalize(side) * in.radius * 1.5;

    // 广告牌四边形 6 个顶点
    var pos = in.p0;
    switch (in.vertex_idx) {
        case 0u: { pos = in.p0 - side; }
        case 1u: { pos = in.p1 - side; }
        case 2u: { pos = in.p1 + side; }
        case 3u: { pos = in.p0 - side; }
        case 4u: { pos = in.p1 + side; }
        default: { pos = in.p0 + side; }
    }

    out.clip_pos = camera.view_proj * vec4<f32>(pos, 1.0);
    out.world_pos = pos;
    out.p0 = in.p0;
    out.p1 = in.p1;
    out.radius = in.radius;
    out.flags = in.flags;
    out.color0 = in.color0;
    out.color1 = in.color1;

    return out;
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_cylinder(in: CylinderVertexOutput) -> FragmentOutput {
    let axis = in.p1 - in.p0;
    let len = length(axis);
    if (len < 1e-4) {
        discard;
    }
    let a_hat = axis / len;

    let ro = camera.camera_pos;
    let rd = normalize(in.world_pos - camera.camera_pos);

    // 射线-圆柱体相交数学推导
    let delta = ro - in.p0;
    let d_perp = rd - dot(rd, a_hat) * a_hat;
    let delta_perp = delta - dot(delta, a_hat) * a_hat;

    let a = dot(d_perp, d_perp);
    if (a < 1e-8) {
        discard;
    }
    let b = 2.0 * dot(d_perp, delta_perp);
    let c = dot(delta_perp, delta_perp) - in.radius * in.radius;

    let disc = b * b - 4.0 * a * c;
    if (disc < 0.0) {
        discard;
    }

    let sqrt_disc = sqrt(disc);
    var t = (-b - sqrt_disc) / (2.0 * a);
    if (t < 0.0) {
        t = (-b + sqrt_disc) / (2.0 * a);
        if (t < 0.0) {
            discard;
        }
    }

    let p_hit = ro + t * rd;
    let h = dot(p_hit - in.p0, a_hat);
    if (h < 0.0 || h > len) {
        discard;
    }

    // 圆柱表面法线
    let p_axis = in.p0 + h * a_hat;
    let normal = normalize(p_hit - p_axis);

    // 双色过渡（中间平滑融合）
    let t_col = smoothstep(0.48, 0.52, h / len);
    var base_color = mix(in.color0, in.color1, t_col);

    // 光照计算（与 sphere impostor 一致的 Key/Ambient 光照）
    let light_dir = normalize(vec3<f32>(0.5, 0.8, 1.0));
    let diff = max(dot(normal, light_dir), 0.0);
    let view_v = normalize(camera.camera_pos - p_hit);
    let half_v = normalize(light_dir + view_v);
    let spec = pow(max(dot(normal, half_v), 0.0), 32.0);

    let lit_rgb = base_color.rgb * (0.35 + 0.65 * diff) + vec3<f32>(0.25) * spec;

    // 数学精确深度写入
    let hit_clip = camera.view_proj * vec4<f32>(p_hit, 1.0);
    let clip_depth = hit_clip.z / max(hit_clip.w, 1e-6);

    var out: FragmentOutput;
    out.color = vec4<f32>(lit_rgb, base_color.a);
    out.depth = clamp(clip_depth, 0.0, 1.0);
    return out;
}

// ---------------------------------------------------------------------------
// Line 纯线条渲染管线
// ---------------------------------------------------------------------------

struct LineVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineVertexInput) -> LineVertexOutput {
    var out: LineVertexOutput;
    out.clip_pos = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineVertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
