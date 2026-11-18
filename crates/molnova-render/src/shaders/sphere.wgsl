// sphere.wgsl — Impostor 球体着色器
// P0-08: 最小球体 ray-casting 实现
// P2: 完整 impostor + LOD + picking

struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec3<f32>,
    _pad: f32,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

struct VertexInput {
    @builtin(vertex_index) vertex_idx: u32,
    @location(0) center: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) center_world: vec3<f32>,
    @location(1) radius: f32,
    @location(2) color: vec4<f32>,
    @location(3) quad_pos: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    // 每个原子画一个面向相机的 quad（2 个三角形）
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[in.vertex_idx];
    
    // TODO: P2 阶段实现完整的 billboard 计算
    // 当前为占位实现
    
    var out: VertexOutput;
    out.center_world = in.center;
    out.radius = in.radius;
    out.color = in.color;
    out.quad_pos = corner * in.radius;
    
    let world_pos = vec3<f32>(corner * in.radius, 0.0) + in.center;
    out.position = uniforms.view_proj * vec4<f32>(world_pos, 1.0);
    
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // TODO: P2 阶段实现完整的 ray-sphere 相交
    // 计算最近正根、法线、光照、真实 depth
    
    // 占位：返回纯色
    return in.color;
}
