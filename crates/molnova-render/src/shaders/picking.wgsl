// picking.wgsl — MolNova GPU 原子精确拾取着色器
//
// 特性：
// 1. 与 sphere.wgsl 保持严格相同的 Ray-Sphere 相交求解与深度投影
// 2. 输出 @location(0) id: u32 为 AtomId + 1（0 保留为背景未命中）
// 3. 几何片元深度写入 @builtin(frag_depth)，实现三维遮挡下的像素级精确拾取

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
var<uniform> uniforms: CameraUniforms;

struct VertexInput {
    @builtin(vertex_index) vertex_idx: u32,
    @builtin(instance_index) instance_idx: u32,
    @location(0) center: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) center_view: vec3<f32>,
    @location(1) radius: f32,
    @location(2) pos_view: vec3<f32>,
    @location(3) @interpolate(flat) atom_id: u32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
    );
    let corner = corners[in.vertex_idx];

    // 将球心变换至相机视图空间
    let center_view = (uniforms.view * vec4<f32>(in.center, 1.0)).xyz;
    let r_scale = max(uniforms.radius_scale, 0.05);
    let effective_radius = in.radius * r_scale;
    let is_ortho = uniforms._pad1.x > 0.5;
    let billboard_radius = effective_radius * select(1.35, 1.08, is_ortho);

    // 近裁剪面/相机穿透保护分支
    var billboard_z = center_view.z;
    if (!is_ortho && center_view.z < 0.0 && (center_view.z + effective_radius) >= -uniforms.near) {
        billboard_z = min(center_view.z, -uniforms.near - 0.005);
    }

    let quad_pos_view = vec3<f32>(center_view.xy + corner * billboard_radius, billboard_z);

    var out: VertexOutput;
    out.clip_pos = uniforms.proj * vec4<f32>(quad_pos_view, 1.0);
    out.center_view = center_view;
    out.radius = effective_radius;
    out.pos_view = quad_pos_view;
    out.atom_id = in.instance_idx;
    return out;
}

struct FragmentOutput {
    @location(0) id: u32,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VertexOutput) -> FragmentOutput {
    let is_ortho = uniforms._pad1.x > 0.5;
    var hit_pos: vec3<f32>;

    if (is_ortho) {
        let dxy = in.pos_view.xy - in.center_view.xy;
        let r2 = in.radius * in.radius;
        let d2 = dot(dxy, dxy);
        if (d2 > r2) {
            discard;
        }
        let dz = sqrt(max(r2 - d2, 0.0));
        hit_pos = vec3<f32>(in.pos_view.xy, in.center_view.z + dz);
    } else {
        let ray_dir = normalize(in.pos_view);
        let oc = in.center_view;
        let b = dot(ray_dir, oc);
        let c = dot(oc, oc) - in.radius * in.radius;
        let discriminant = b * b - c;

        if (discriminant < 0.0) {
            discard;
        }

        let sqrt_d = sqrt(discriminant);
        var t = b - sqrt_d;

        if (c < 0.0) {
            t = b + sqrt_d;
        }

        if (t <= 0.0) {
            discard;
        }

        hit_pos = ray_dir * t;
        if (hit_pos.z > -uniforms.near || hit_pos.z < -uniforms.far) {
            discard;
        }
    }

    // 投影至裁剪空间写入真实深度
    let hit_clip = uniforms.proj * vec4<f32>(hit_pos, 1.0);
    let frag_depth = hit_clip.z / hit_clip.w;

    if (frag_depth < 0.0 || frag_depth > 1.0) {
        discard;
    }

    var out: FragmentOutput;
    // 写入 AtomId + 1，0 严格代表背景未命中
    out.id = in.atom_id + 1u;
    out.depth = frag_depth;
    return out;
}
