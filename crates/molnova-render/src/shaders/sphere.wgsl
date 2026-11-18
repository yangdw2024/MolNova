// sphere.wgsl — MolNova Ray-Casting Impostor 球体着色器
//
// 特性：
// 1. 面向相机的 billboard 四边形，在相机观察空间生成
// 2. 片元着色器解精确 ray-sphere 方程，像素级真实球面法线与 Blinn-Phong 光照
// 3. 将真实空间 hit 点投影写入 @builtin(frag_depth)，实现精准球面遮挡与三维相交
// 4. 相机穿透保护与近裁剪面保护分支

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
    @location(0) center: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) center_view: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
    @location(3) pos_view: vec3<f32>,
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

    // Billboard 扩展尺寸：放大 1.35 倍确保透视投影下球体轮廓边缘不被四边形裁剪
    let billboard_radius = effective_radius * 1.35;

    // 近裁剪面/相机穿透保护分支：
    // 在右手法则视图空间下，相机朝向 -Z 方向，可见物体深度 center_view.z < 0。
    // 近裁剪面位于 z = -uniforms.near。
    var billboard_z = center_view.z;
    if (center_view.z < 0.0 && (center_view.z + effective_radius) >= -uniforms.near) {
        billboard_z = min(center_view.z, -uniforms.near - 0.005);
    }

    let quad_pos_view = vec3<f32>(center_view.xy + corner * billboard_radius, billboard_z);

    var out: VertexOutput;
    out.clip_pos = uniforms.proj * vec4<f32>(quad_pos_view, 1.0);
    out.center_view = center_view;
    out.radius = effective_radius;
    out.color = in.color;
    out.pos_view = quad_pos_view;
    return out;
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VertexOutput) -> FragmentOutput {
    // 1. 视图空间视线方向：相机在原点 (0, 0, 0)，指向四边形顶点位置
    let ray_dir = normalize(in.pos_view);

    // 2. 解 Ray-Sphere 方程: |t * ray_dir - center_view|^2 = radius^2
    //    t^2 - 2 * t * (ray_dir · center_view) + (|center_view|^2 - radius^2) = 0
    let oc = in.center_view;
    let b = dot(ray_dir, oc);
    let c = dot(oc, oc) - in.radius * in.radius;
    let discriminant = b * b - c;

    // 判别式小于 0 说明光线未击中球体，直接 discard
    if (discriminant < 0.0) {
        discard;
    }

    let sqrt_d = sqrt(discriminant);
    var t = b - sqrt_d;

    // 相机在球内保护分支：若 c < 0，说明相机位于球体内部，前方第一个交点在背后，取退出交点
    if (c < 0.0) {
        t = b + sqrt_d;
    }

    if (t <= 0.0) {
        discard;
    }

    let hit_pos = ray_dir * t;

    // 近/远裁剪面深度保护分支
    if (hit_pos.z > -uniforms.near || hit_pos.z < -uniforms.far) {
        discard;
    }

    // 视图空间球面真实单位法线
    let normal = normalize(hit_pos - in.center_view);

    // 将球面接触点投影至裁剪空间，计算并写入真实片元深度
    let hit_clip = uniforms.proj * vec4<f32>(hit_pos, 1.0);
    let frag_depth = hit_clip.z / hit_clip.w;

    if (frag_depth < 0.0 || frag_depth > 1.0) {
        discard;
    }

    // 3. 真实光照计算（视图空间双光源 + Blinn-Phong 高光）
    let view_dir = normalize(-hit_pos);

    let key_light = normalize(vec3<f32>(0.35, 0.55, 0.75));
    let fill_light = normalize(vec3<f32>(-0.4, -0.3, 0.6));

    let diff_key = max(dot(normal, key_light), 0.0);
    let diff_fill = max(dot(normal, fill_light), 0.0) * 0.35;
    let ambient = 0.22;

    let half_vec = normalize(key_light + view_dir);
    let spec = pow(max(dot(normal, half_vec), 0.0), 32.0) * 0.45;

    let lighting = ambient + diff_key * 0.75 + diff_fill;
    let rgb = in.color.rgb * lighting + vec3<f32>(1.0, 1.0, 1.0) * spec;

    var out: FragmentOutput;
    out.color = vec4<f32>(rgb, in.color.a);
    out.depth = frag_depth;
    return out;
}
