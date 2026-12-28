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
    style_params: vec4<f32>,
    fog_color_density: vec4<f32>,
    light_dir_and_extra: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniforms;

struct ExplorerUniforms {
    flags_and_radii: vec4<f32>,
    focus_and_sonar: vec4<f32>,
    sonar_origin_and_mode: vec4<f32>,
    highlight_color: vec4<f32>,
    clip_center_and_pad: vec4<f32>,
};

@group(0) @binding(1)
var<uniform> explorer: ExplorerUniforms;

fn bayer4x4(p: vec2<f32>) -> f32 {
    let x = i32(floor(p.x)) & 3;
    let y = i32(floor(p.y)) & 3;
    let idx = y * 4 + x;
    var vals = array<f32, 16>(
         0.0,  8.0,  2.0, 10.0,
        12.0,  4.0, 14.0,  6.0,
         3.0, 11.0,  1.0,  9.0,
        15.0,  7.0, 13.0,  5.0
    );
    return (vals[idx] + 0.5) / 16.0;
}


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

    // 计算视线方向并得到圆柱侧向展开向量（兼容透视与正交投影）
    let is_ortho = camera._pad1.x > 0.5;
    let mid = (in.p0 + in.p1) * 0.5;
    let ortho_forward = normalize(-vec3<f32>(camera.view[0][2], camera.view[1][2], camera.view[2][2]));
    let view_dir = select(normalize(mid - camera.camera_pos), ortho_forward, is_ortho);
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

    let is_ortho = camera._pad1.x > 0.5;
    let ortho_forward = normalize(-vec3<f32>(camera.view[0][2], camera.view[1][2], camera.view[2][2]));
    let rd = select(normalize(in.world_pos - camera.camera_pos), ortho_forward, is_ortho);
    // 正交模式仅后退 4 倍键半径（杜绝 1000.0 引起的 f32 精度条纹与 Z-fighting）
    let ro = select(camera.camera_pos, in.world_pos - ortho_forward * (in.radius * 4.0), is_ortho);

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

    // 多模式科研材质与球体着色器严格统一
    let shading_mode = camera.style_params.x;
    let outline_strength = clamp(camera.style_params.y, 0.0, 1.0);
    let spec_strength = clamp(camera.style_params.z, 0.0, 1.8);
    let ambient_ao = clamp(camera.style_params.w, 0.05, 0.85);

    // 将法线与视线转入视图空间，保证主光方向跟随相机（与 sphere.wgsl 一致）
    let n_view = normalize((camera.view * vec4<f32>(normal, 0.0)).xyz);
    let v_view = select(normalize(-(camera.view * vec4<f32>(p_hit, 1.0)).xyz), vec3<f32>(0.0, 0.0, 1.0), is_ortho);
    let raw_light = camera.light_dir_and_extra.xyz;
    let key_light = select(normalize(vec3<f32>(0.38, 0.56, 0.74)), normalize(raw_light), length(raw_light) > 0.1);
    let fill_light = normalize(vec3<f32>(-key_light.x * 0.85, -key_light.y * 0.45, max(key_light.z, 0.35)));
    let ndotk = dot(n_view, key_light);
    let diff_key = max(ndotk, 0.0);
    let diff_fill = max(dot(n_view, fill_light), 0.0);
    let ndotv = max(dot(n_view, v_view), 0.0);
    let half_v = normalize(key_light + v_view);
    let ndoth = max(dot(n_view, half_v), 0.0);

    var lit_rgb = base_color.rgb;
    let hemi_t = clamp(n_view.y * 0.5 + 0.5, 0.0, 1.0);
    let hemi_env = mix(vec3<f32>(0.78, 0.84, 0.94), vec3<f32>(1.03, 1.01, 0.98), hemi_t);
    if (shading_mode < 0.5) {
        let spec = pow(ndoth, 48.0) * (spec_strength * 0.72);
        let rim = pow(1.0 - ndotv, 3.0) * 0.12;
        lit_rgb = base_color.rgb * (ambient_ao * hemi_env + vec3<f32>(0.76 * diff_key + 0.24 * diff_fill))
            + vec3<f32>(0.88, 0.94, 1.0) * rim
            + vec3<f32>(1.0) * spec;
    } else if (shading_mode < 1.5) {
        let wrap = clamp((ndotk + 0.52) / 1.52, 0.0, 1.0);
        let soft_ao = mix(0.68, 1.0, pow(ndotv, 0.42));
        lit_rgb = base_color.rgb * (ambient_ao * 0.85 * hemi_env + vec3<f32>(wrap * 0.78 + diff_fill * 0.16)) * soft_ao;
    } else if (shading_mode < 2.5) {
        let band = select(select(0.68, 0.90, ndotk > 0.12), 1.06, ndotk > 0.62);
        lit_rgb = base_color.rgb * band;
    } else if (shading_mode < 3.5) {
        let spec = pow(ndoth, 80.0) * (spec_strength * 1.25);
        let fresnel = pow(1.0 - ndotv, 2.5) * 0.35;
        lit_rgb = base_color.rgb * (ambient_ao * 0.72 + diff_key * 0.86 + diff_fill * 0.22)
            + mix(base_color.rgb, vec3<f32>(1.0), 0.55) * fresnel
            + vec3<f32>(1.0) * spec;
    } else if (shading_mode < 4.5) {
        let subtle = mix(0.88, 1.04, clamp(ndotk * 0.5 + 0.5, 0.0, 1.0));
        lit_rgb = base_color.rgb * subtle;
    } else if (shading_mode < 5.5) {
        let glow = pow(1.0 - ndotv, 2.0);
        lit_rgb = base_color.rgb * (0.14 + diff_key * 0.20)
            + mix(base_color.rgb, vec3<f32>(0.85, 0.96, 1.0), 0.45) * (glow * 1.35);
    } else {
        // 6: Tachyon AO Chalky（与 sphere.wgsl 严格统一的哑光柔焦顶刊键圆柱）
        let wrap = clamp((ndotk + 0.32) / 1.32, 0.0, 1.0);
        let chalk_diff = mix(wrap, pow(max(ndotk, 0.0), 0.92), 0.42);
        let soft_crevice = mix(0.68, 1.0, pow(ndotv, 0.38));
        let velvet = pow(1.0 - ndotv, 2.8) * 0.04;
        let lighting = (ambient_ao * 0.62 * hemi_env + vec3<f32>(chalk_diff * 0.52 + diff_fill * 0.14)) * soft_crevice;
        let satin = pow(ndoth, 24.0) * (spec_strength * 0.07);
        lit_rgb = base_color.rgb * lighting + base_color.rgb * velvet + vec3<f32>(1.0) * satin;
    }

    if (outline_strength > 0.01) {
        let edge_width = 0.18 + outline_strength * 0.24;
        let edge_factor = smoothstep(edge_width - 0.06, edge_width + 0.05, ndotv);
        let ink_color = vec3<f32>(0.012, 0.016, 0.024);
        lit_rgb = mix(ink_color, lit_rgb, mix(1.0, edge_factor, outline_strength));
    }

    let fog_density = clamp(camera.fog_color_density.w, 0.0, 1.0);
    if (fog_density > 0.01) {
        let hit_view = (camera.view * vec4<f32>(p_hit, 1.0)).xyz;
        let target_dist = max(camera._pad1.y, 1.0);
        let rel = (-hit_view.z - target_dist * 0.82) / max(target_dist * 1.15, 1.0);
        let fog_t = clamp(rel, 0.0, 1.0) * fog_density * 0.88;
        lit_rgb = mix(lit_rgb, camera.fog_color_density.xyz, fog_t);
    }

    // Explorer mode: anti-face-blocking bubble + local headlamp + sonar wave ring
    if (explorer.flags_and_radii.x > 0.5) {
        let eye_dist = length(p_hit - camera.camera_pos);
        let bubble_r = max(explorer.flags_and_radii.y, 0.0);
        let fade_w = max(explorer.flags_and_radii.z, 0.001);
        if (eye_dist < bubble_r) {
            discard;
        }
        if (eye_dist < bubble_r + fade_w) {
            let t_fade = (eye_dist - bubble_r) / fade_w;
            if (bayer4x4(in.clip_pos.xy) > t_fade) {
                discard;
            }
        }
        let focus_r = max(explorer.focus_and_sonar.x, bubble_r + 1.0);
        let headlamp_boost = max(explorer.flags_and_radii.w, 0.0);
        if (headlamp_boost > 0.0 && eye_dist < focus_r) {
            let hl = 1.0 - clamp((eye_dist - bubble_r) / max(focus_r - bubble_r, 1.0), 0.0, 1.0);
            lit_rgb = lit_rgb * (1.0 + headlamp_boost * hl * hl);
        }
        let sonar_r = explorer.focus_and_sonar.z;
        let sonar_w = max(explorer.focus_and_sonar.w, 0.001);
        if (sonar_r > 0.0) {
            let d_s = abs(eye_dist - sonar_r);
            if (d_s < sonar_w) {
                let ring = 1.0 - d_s / sonar_w;
                lit_rgb = mix(lit_rgb, explorer.highlight_color.rgb, clamp(ring * ring * 0.78, 0.0, 0.85));
            }
        }
    }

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
