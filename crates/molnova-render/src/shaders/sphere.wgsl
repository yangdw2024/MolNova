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
    style_params: vec4<f32>,
    fog_color_density: vec4<f32>,
    light_dir_and_extra: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: CameraUniforms;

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
    let is_ortho = uniforms._pad1.x > 0.5;

    // Billboard 扩展尺寸：透视投影放大 1.35 倍防轮廓裁剪，正交投影 1.08 倍即可
    let billboard_radius = effective_radius * select(1.35, 1.08, is_ortho);

    // 近裁剪面/相机穿透保护分支（仅透视模式需要）
    var billboard_z = center_view.z;
    if (!is_ortho && center_view.z < 0.0 && (center_view.z + effective_radius) >= -uniforms.near) {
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
    let is_ortho = uniforms._pad1.x > 0.5;
    var hit_pos: vec3<f32>;
    var view_dir: vec3<f32>;

    if (is_ortho) {
        let dxy = in.pos_view.xy - in.center_view.xy;
        let r2 = in.radius * in.radius;
        let d2 = dot(dxy, dxy);
        if (d2 > r2) {
            discard;
        }
        let dz = sqrt(max(r2 - d2, 0.0));
        hit_pos = vec3<f32>(in.pos_view.xy, in.center_view.z + dz);
        view_dir = vec3<f32>(0.0, 0.0, 1.0);
    } else {
        // 1. 视图空间视线方向：相机在原点 (0, 0, 0)，指向四边形顶点位置
        let ray_dir = normalize(in.pos_view);

        // 2. 解 Ray-Sphere 方程: |t * ray_dir - center_view|^2 = radius^2
        let oc = in.center_view;
        let b = dot(ray_dir, oc);
        let c = dot(oc, oc) - in.radius * in.radius;
        let discriminant = b * b - c;

        if (discriminant < 0.0) {
            discard;
        }

        let sqrt_d = sqrt(discriminant);
        var t = b - sqrt_d;

        // 相机在球内保护分支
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
        view_dir = normalize(-hit_pos);
    }

    // 视图空间球面真实单位法线
    let normal = normalize(hit_pos - in.center_view);

    // 将球面接触点投影至裁剪空间，计算并写入真实片元深度
    let hit_clip = uniforms.proj * vec4<f32>(hit_pos, 1.0);
    let frag_depth = hit_clip.z / hit_clip.w;

    if (frag_depth < 0.0 || frag_depth > 1.0) {
        discard;
    }

    // 3. 多模式科研渲染材质（Studio PBR / ChimeraX 柔光 / 论文插画 Goodsell / 高光琉璃 / 学术平铺）
    let shading_mode = uniforms.style_params.x;
    let outline_strength = clamp(uniforms.style_params.y, 0.0, 1.0);
    let spec_strength = clamp(uniforms.style_params.z, 0.0, 1.8);
    let ambient_ao = clamp(uniforms.style_params.w, 0.05, 0.85);

    let raw_light = uniforms.light_dir_and_extra.xyz;
    let key_light = select(normalize(vec3<f32>(0.38, 0.56, 0.74)), normalize(raw_light), length(raw_light) > 0.1);
    let fill_light = normalize(vec3<f32>(-key_light.x * 0.85, -key_light.y * 0.45, max(key_light.z, 0.35)));
    let ndotk = dot(normal, key_light);
    let diff_key = max(ndotk, 0.0);
    let diff_fill = max(dot(normal, fill_light), 0.0);
    let ndotv = max(dot(normal, view_dir), 0.0);
    let half_vec = normalize(key_light + view_dir);
    let ndoth = max(dot(normal, half_vec), 0.0);

    var rgb = in.color.rgb;
    // ChimeraX / PyMOL 级三点半球天光漫反射（暖白主光 + 顶部柔天光 + 底部冷反射，彻底告别廉价单光塑料感）
    let hemi_t = clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
    let hemi_env = mix(vec3<f32>(0.78, 0.84, 0.94), vec3<f32>(1.03, 1.01, 0.98), hemi_t);
    if (shading_mode < 0.5) {
        // 0: Studio PBR（影棚写实三点光照 + 半球柔光）
        let spec = pow(ndoth, 56.0) * spec_strength;
        let soft_sheen = pow(ndoth, 14.0) * (spec_strength * 0.14);
        let rim = pow(1.0 - ndotv, 2.8) * 0.16;
        let lighting = ambient_ao * hemi_env + vec3<f32>(diff_key * 0.78 + diff_fill * 0.24);
        rgb = in.color.rgb * lighting
            + vec3<f32>(0.88, 0.94, 1.0) * rim
            + vec3<f32>(1.0, 1.0, 1.0) * (spec + soft_sheen);
    } else if (shading_mode < 1.5) {
        // 1: ChimeraX Soft Clay（柔光瓷器 / 半兰伯特半球软阴影）
        let wrap = clamp((ndotk + 0.52) / 1.52, 0.0, 1.0);
        let soft_ao = mix(0.64, 1.0, pow(ndotv, 0.42));
        let spec = pow(ndoth, 24.0) * spec_strength * 0.32;
        rgb = in.color.rgb * (ambient_ao * 0.85 * hemi_env + vec3<f32>(wrap * 0.78 + diff_fill * 0.16)) * soft_ao
            + vec3<f32>(1.0, 1.0, 1.0) * spec;
    } else if (shading_mode < 2.5) {
        // 2: Publication Goodsell / Toon（顶级期刊插画分层色阶 + 锐利描边）
        let band = select(select(0.66, 0.88, ndotk > 0.12), 1.06, ndotk > 0.62);
        let spec = select(0.0, 0.22 * spec_strength, ndoth > 0.94);
        rgb = in.color.rgb * band + vec3<f32>(1.0, 1.0, 1.0) * spec;
    } else if (shading_mode < 3.5) {
        // 3: Glossy Metallic（高光琉璃 / 封面大片双高光）
        let spec1 = pow(ndoth, 96.0) * (spec_strength * 1.45);
        let spec2 = pow(ndoth, 18.0) * (spec_strength * 0.32);
        let fresnel = pow(1.0 - ndotv, 2.5) * 0.40;
        let lighting = ambient_ao * 0.72 + diff_key * 0.88 + diff_fill * 0.24;
        rgb = in.color.rgb * lighting
            + mix(in.color.rgb, vec3<f32>(1.0, 1.0, 1.0), 0.55) * (spec2 + fresnel)
            + vec3<f32>(1.0, 1.0, 1.0) * spec1;
    } else if (shading_mode < 4.5) {
        // 4: Flat Technical（平铺学术简图）
        let subtle = mix(0.88, 1.04, clamp(ndotk * 0.5 + 0.5, 0.0, 1.0));
        rgb = in.color.rgb * subtle;
    } else if (shading_mode < 5.5) {
        // 5: Rim Glow / X-Ray（荧光轮廓封面大片）
        let glow = pow(1.0 - ndotv, 2.1);
        let core = in.color.rgb * (0.14 + diff_key * 0.22);
        let edge = mix(in.color.rgb, vec3<f32>(0.85, 0.96, 1.0), 0.45) * (glow * 1.45);
        let spec = pow(ndoth, 64.0) * (spec_strength * 0.65);
        rgb = core + edge + vec3<f32>(1.0, 1.0, 1.0) * spec;
    } else {
        // 6: Tachyon AO Chalky（对标并超越 VMD/Tachyon 哑光柔焦顶刊 CPK 质感）
        let wrap = clamp((ndotk + 0.32) / 1.32, 0.0, 1.0);
        let chalk_diff = mix(wrap, pow(max(ndotk, 0.0), 0.92), 0.42);
        let soft_crevice = mix(0.68, 1.0, pow(ndotv, 0.38));
        let velvet = pow(1.0 - ndotv, 2.8) * 0.04;
        let lighting = (ambient_ao * 0.62 * hemi_env + vec3<f32>(chalk_diff * 0.52 + diff_fill * 0.14)) * soft_crevice;
        let satin = pow(ndoth, 24.0) * (spec_strength * 0.07);
        rgb = in.color.rgb * lighting + in.color.rgb * velvet + vec3<f32>(1.0, 1.0, 1.0) * satin;
    }

    // 4. 解析级黑色轮廓描边（任意放大倍率下零锯齿）
    if (outline_strength > 0.01) {
        let edge_width = 0.20 + outline_strength * 0.28;
        let edge_factor = smoothstep(edge_width - 0.07, edge_width + 0.05, ndotv);
        let ink_color = vec3<f32>(0.012, 0.016, 0.024);
        rgb = mix(ink_color, rgb, mix(1.0, edge_factor, outline_strength));
    }

    // 5. 大气深度雾效（以目标中心距离为基准，远处原子自然融入画布底色）
    let fog_density = clamp(uniforms.fog_color_density.w, 0.0, 1.0);
    if (fog_density > 0.01) {
        let target_dist = max(uniforms._pad1.y, 1.0);
        let frag_dist = -hit_pos.z;
        let rel = (frag_dist - target_dist * 0.82) / max(target_dist * 1.15, 1.0);
        let fog_t = clamp(rel, 0.0, 1.0) * fog_density * 0.88;
        rgb = mix(rgb, uniforms.fog_color_density.xyz, fog_t);
    }

    // 6. Explorer mode: anti-face-blocking bubble + local headlamp + sonar wave ring
    if (explorer.flags_and_radii.x > 0.5) {
        let eye_dist = select(length(hit_pos), -hit_pos.z, is_ortho);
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
            rgb = rgb * (1.0 + headlamp_boost * hl * hl);
        }
        let sonar_r = explorer.focus_and_sonar.z;
        let sonar_w = max(explorer.focus_and_sonar.w, 0.001);
        if (sonar_r > 0.0) {
            let d_s = abs(eye_dist - sonar_r);
            if (d_s < sonar_w) {
                let ring = 1.0 - d_s / sonar_w;
                rgb = mix(rgb, explorer.highlight_color.rgb, clamp(ring * ring * 0.78, 0.0, 0.85));
            }
        }
    }

    var out: FragmentOutput;
    out.color = vec4<f32>(rgb, in.color.a);
    out.depth = frag_depth;
    return out;
}
