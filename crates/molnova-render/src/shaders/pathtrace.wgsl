// pathtrace.wgsl — MolNova Pure WGSL @compute Analytical BVH Offline Path Tracer
//
// Universal WebGPU compute shader (zero RTX/ray_query hardware dependency):
// - Traverses flat 32-byte LBVH/SAH binary tree over analytical spheres, analytical
//   dual-colored cylinders, and translucent volumetric isosurface triangles
// - Supports Orthographic & Perspective projection + optional thin-lens Depth of Field
// - Soft area-light cast shadows + multi-bounce cosine-weighted diffuse GI + Tachyon AOChalky / Glossy / EdgyGlass
// - Separate straight-alpha RGB accumulation so transparent 600 DPI exports have zero dark fringe

struct PtUniforms {
    cam_origin: vec4<f32>,    // xyz = eye (world Å), w = is_ortho (1.0 or 0.0)
    cam_forward: vec4<f32>,   // xyz = unit forward, w = focal_dist
    cam_right: vec4<f32>,     // xyz = unit right * half_width, w = dof_aperture
    cam_up: vec4<f32>,        // xyz = unit up * half_height, w = light_softness
    light_dir: vec4<f32>,     // xyz = unit key light dir (world), w = direct_intensity
    bg_color: vec4<f32>,      // xyz = linear background rgb, w = transparent_bg (1.0 or 0.0)
    env_params: vec4<f32>,    // x = ambient_strength, y = roughness_bias, z = spec_strength, w = unused
    dims_and_seed: vec4<u32>, // x = width, y = height, z = sample_start, w = sample_batch_count
    counts: vec4<u32>,        // x = node_count, y = prim_count, z = max_bounces, w = total_spp
};

struct BvhNode {
    aabb_min: vec3<f32>,
    data0: u32, // leaf: first_prim; internal: right_child_idx (left = self + 1)
    aabb_max: vec3<f32>,
    data1: u32, // leaf: prim_count (> 0); internal: 0
};

struct PtPrimitive {
    a: vec4<f32>,      // sphere: [cx,cy,cz,r]; cyl: [p0x,p0y,p0z,r]; tri: [v0x,v0y,v0z,0]
    b: vec4<f32>,      // sphere: [rough,metal,0,0]; cyl: [p1x,p1y,p1z,0]; tri: [v1x,v1y,v1z,0]
    c: vec4<f32>,      // tri: [v2x,v2y,v2z,0]
    color0: vec4<f32>, // linear RGBA
    color1: vec4<f32>, // cyl: linear color1 RGBA; tri: smooth face normal xyz + alpha
    prim_flags: vec4<u32>,   // x = prim_type (0=sphere,1=cyl,2=tri), y = mat_type (0=ao_chalky,1=glossy,2=edgy_glass)
};

@group(0) @binding(0) var<uniform> u: PtUniforms;
@group(0) @binding(1) var<storage, read> nodes: array<BvhNode>;
@group(0) @binding(2) var<storage, read> prims: array<PtPrimitive>;
@group(0) @binding(3) var<storage, read_write> accum: array<vec4<f32>>;

struct HitInfo {
    t: f32,
    pos: vec3<f32>,
    normal: vec3<f32>,
    color: vec3<f32>,
    alpha: f32,
    mat_type: u32,
    hit: bool,
};

fn safe_inv(v: f32) -> f32 {
    if (abs(v) < 1e-8) {
        return select(-1e12, 1e12, v >= 0.0);
    }
    return 1.0 / v;
}

// Fast PCG hash RNG
fn pcg_next(state: ptr<function, u32>) -> f32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    let res = (word >> 22u) ^ word;
    return f32(res) * (1.0 / 4294967296.0);
}

fn build_onb(n: vec3<f32>) -> mat3x3<f32> {
    let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.z) < 0.999);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return mat3x3<f32>(t, b, n);
}

fn sample_cosine_hemisphere(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let r = sqrt(clamp(u1, 0.0, 1.0));
    let phi = 6.2831853 * u2;
    let local_d = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - u1)));
    let onb = build_onb(n);
    return normalize(onb * local_d);
}

fn sample_disk(u1: f32, u2: f32) -> vec2<f32> {
    let r = sqrt(clamp(u1, 0.0, 1.0));
    let phi = 6.2831853 * u2;
    return vec2<f32>(r * cos(phi), r * sin(phi));
}

fn intersect_aabb(ro: vec3<f32>, inv_d: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, t_max: f32) -> f32 {
    let t0 = (bmin - ro) * inv_d;
    let t1 = (bmax - ro) * inv_d;
    let tmin_v = min(t0, t1);
    let tmax_v = max(t0, t1);
    let t_enter = max(max(tmin_v.x, tmin_v.y), max(tmin_v.z, 0.0));
    let t_exit = min(min(tmax_v.x, tmax_v.y), min(tmax_v.z, t_max));
    return select(1e30, t_enter, t_exit >= t_enter);
}

fn test_primitive(p: PtPrimitive, ro: vec3<f32>, rd: vec3<f32>, t_min: f32, best: ptr<function, HitInfo>, skip_translucent: bool) {
    let ptype = p.prim_flags.x;
    if (skip_translucent && p.color0.a < 0.96) {
        return;
    }
    if (ptype == 0u) {
        // Analytical sphere
        let center = p.a.xyz;
        let radius = p.a.w;
        let oc = ro - center;
        let b = dot(oc, rd);
        let c = dot(oc, oc) - radius * radius;
        let disc = b * b - c;
        if (disc < 0.0) {
            return;
        }
        let sd = sqrt(disc);
        var t = -b - sd;
        if (t < t_min || t >= (*best).t) {
            t = -b + sd;
            if (t < t_min || t >= (*best).t) {
                return;
            }
        }
        let hit_p = ro + rd * t;
        (*best).t = t;
        (*best).pos = hit_p;
        (*best).normal = normalize(hit_p - center);
        (*best).color = p.color0.rgb;
        (*best).alpha = p.color0.a;
        (*best).mat_type = p.prim_flags.y;
        (*best).hit = true;
    } else if (ptype == 1u) {
        // Analytical dual-colored cylinder
        let p0 = p.a.xyz;
        let radius = p.a.w;
        let p1 = p.b.xyz;
        let axis = p1 - p0;
        let len = length(axis);
        if (len < 1e-5) {
            return;
        }
        let a_hat = axis / len;
        let delta = ro - p0;
        let d_perp = rd - dot(rd, a_hat) * a_hat;
        let delta_perp = delta - dot(delta, a_hat) * a_hat;
        let qa = dot(d_perp, d_perp);
        if (qa < 1e-8) {
            return;
        }
        let qb = 2.0 * dot(d_perp, delta_perp);
        let qc = dot(delta_perp, delta_perp) - radius * radius;
        let disc = qb * qb - 4.0 * qa * qc;
        if (disc < 0.0) {
            return;
        }
        let sd = sqrt(disc);
        var t = (-qb - sd) / (2.0 * qa);
        if (t < t_min || t >= (*best).t) {
            t = (-qb + sd) / (2.0 * qa);
            if (t < t_min || t >= (*best).t) {
                return;
            }
        }
        let hit_p = ro + rd * t;
        let h = dot(hit_p - p0, a_hat);
        if (h < 0.0 || h > len) {
            return;
        }
        let p_axis = p0 + a_hat * h;
        let t_col = smoothstep(0.47, 0.53, h / len);
        (*best).t = t;
        (*best).pos = hit_p;
        (*best).normal = normalize(hit_p - p_axis);
        (*best).color = mix(p.color0.rgb, p.color1.rgb, t_col);
        (*best).alpha = mix(p.color0.a, p.color1.a, t_col);
        (*best).mat_type = p.prim_flags.y;
        (*best).hit = true;
    } else {
        // Moller-Trumbore triangle (volumetric isosurface)
        let v0 = p.a.xyz;
        let v1 = p.b.xyz;
        let v2 = p.c.xyz;
        let e1 = v1 - v0;
        let e2 = v2 - v0;
        let h_v = cross(rd, e2);
        let det = dot(e1, h_v);
        if (abs(det) < 1e-7) {
            return;
        }
        let inv_det = 1.0 / det;
        let s = ro - v0;
        let bu = inv_det * dot(s, h_v);
        if (bu < 0.0 || bu > 1.0) {
            return;
        }
        let q = cross(s, e1);
        let bv = inv_det * dot(rd, q);
        if (bv < 0.0 || bu + bv > 1.0) {
            return;
        }
        let t = inv_det * dot(e2, q);
        if (t < t_min || t >= (*best).t) {
            return;
        }
        let raw_n = select(normalize(cross(e1, e2)), normalize(p.color1.xyz), length(p.color1.xyz) > 0.1);
        let n = select(-raw_n, raw_n, dot(raw_n, rd) < 0.0);
        (*best).t = t;
        (*best).pos = ro + rd * t;
        (*best).normal = n;
        (*best).color = p.color0.rgb;
        (*best).alpha = p.color0.a;
        (*best).mat_type = p.prim_flags.y;
        (*best).hit = true;
    }
}

fn trace_scene(ro: vec3<f32>, rd: vec3<f32>, t_min: f32, t_max: f32, skip_translucent: bool) -> HitInfo {
    var best: HitInfo;
    best.t = t_max;
    best.hit = false;
    best.alpha = 0.0;
    best.mat_type = 0u;
    best.pos = vec3<f32>(0.0);
    best.normal = vec3<f32>(0.0, 0.0, 1.0);
    best.color = vec3<f32>(0.0);

    if (u.counts.x == 0u || u.counts.y == 0u) {
        return best;
    }

    let inv_d = vec3<f32>(safe_inv(rd.x), safe_inv(rd.y), safe_inv(rd.z));
    var stack: array<u32, 64>;
    var sp: i32 = 0;
    stack[0] = 0u;
    sp = 1;

    while (sp > 0) {
        sp = sp - 1;
        let idx = stack[sp];
        let node = nodes[idx];
        let enter = intersect_aabb(ro, inv_d, node.aabb_min, node.aabb_max, best.t);
        if (enter >= best.t) {
            continue;
        }
        if (node.data1 > 0u) {
            let first = node.data0;
            let end_i = first + node.data1;
            for (var i: u32 = first; i < end_i; i = i + 1u) {
                test_primitive(prims[i], ro, rd, t_min, &best, skip_translucent);
            }
        } else {
            let left_idx = idx + 1u;
            let right_idx = node.data0;
            let nl = nodes[left_idx];
            let nr = nodes[right_idx];
            let tl = intersect_aabb(ro, inv_d, nl.aabb_min, nl.aabb_max, best.t);
            let tr = intersect_aabb(ro, inv_d, nr.aabb_min, nr.aabb_max, best.t);
            if (tl < tr) {
                if (tr < best.t && sp < 63) {
                    stack[sp] = right_idx;
                    sp = sp + 1;
                }
                if (tl < best.t && sp < 63) {
                    stack[sp] = left_idx;
                    sp = sp + 1;
                }
            } else {
                if (tl < best.t && sp < 63) {
                    stack[sp] = left_idx;
                    sp = sp + 1;
                }
                if (tr < best.t && sp < 63) {
                    stack[sp] = right_idx;
                    sp = sp + 1;
                }
            }
        }
    }
    return best;
}

fn trace_shadow_occluded(ro: vec3<f32>, rd: vec3<f32>) -> bool {
    let hit = trace_scene(ro, rd, 0.002, 1e20, true);
    return hit.hit;
}

fn env_dome_radiance(dir: vec3<f32>) -> vec3<f32> {
    let up_t = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    // Soft studio dome: cool slate bounce from below, warm neutral softbox from above
    let base = mix(vec3<f32>(0.76, 0.82, 0.92), vec3<f32>(1.04, 1.02, 0.99), up_t);
    return base * u.env_params.x;
}

@compute @workgroup_size(8, 8, 1)
fn cs_pathtrace(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.dims_and_seed.x;
    let h = u.dims_and_seed.y;
    if (gid.x >= w || gid.y >= h) {
        return;
    }

    let pix_idx = gid.y * w + gid.x;
    let sample_start = u.dims_and_seed.z;
    let batch_count = u.dims_and_seed.w;
    let max_bounces = clamp(u.counts.z, 1u, 4u);
    let key_l = normalize(u.light_dir.xyz);
    let key_onb = build_onb(key_l);
    let direct_power = u.light_dir.w;
    let light_soft = max(u.cam_up.w, 0.01);
    let spec_strength = u.env_params.z;

    var sum_rgb = vec3<f32>(0.0);
    var sum_alpha: f32 = 0.0;
    if (sample_start > 0u) {
        let prev = accum[pix_idx];
        sum_rgb = prev.rgb;
        sum_alpha = prev.a;
    }

    for (var s: u32 = 0u; s < batch_count; s = s + 1u) {
        let sample_id = sample_start + s;
        var rng = pix_idx * 1973u + sample_id * 9277u + 26699u;

        // Low-discrepancy R2 subpixel jitter for crisp anti-aliasing
        let jx = fract(0.5 + f32(sample_id) * 0.75487766 + pcg_next(&rng) * 0.25);
        let jy = fract(0.5 + f32(sample_id) * 0.56984029 + pcg_next(&rng) * 0.25);
        let ndc_x = ((f32(gid.x) + jx) / f32(w)) * 2.0 - 1.0;
        let ndc_y = 1.0 - ((f32(gid.y) + jy) / f32(h)) * 2.0;

        var ro: vec3<f32>;
        var rd: vec3<f32>;
        let offset_plane = u.cam_right.xyz * ndc_x + u.cam_up.xyz * ndc_y;
        if (u.cam_origin.w > 0.5) {
            // Orthographic camera
            ro = u.cam_origin.xyz + offset_plane;
            rd = normalize(u.cam_forward.xyz);
        } else {
            // Perspective camera + optional thin-lens DoF
            ro = u.cam_origin.xyz;
            rd = normalize(u.cam_forward.xyz + offset_plane);
            let aperture = u.cam_right.w;
            if (aperture > 1e-4) {
                let focus_pt = ro + rd * u.cam_forward.w;
                let lens = sample_disk(pcg_next(&rng), pcg_next(&rng)) * aperture;
                let rx = normalize(u.cam_right.xyz);
                let ry = normalize(u.cam_up.xyz);
                ro = ro + rx * lens.x + ry * lens.y;
                rd = normalize(focus_pt - ro);
            }
        }

        // Front-to-back translucency composition + multi-bounce diffuse GI on opaque hit
        var sample_radiance = vec3<f32>(0.0);
        var transmit: f32 = 1.0;
        var hit_any = false;
        var cur_ro = ro;
        var cur_rd = rd;

        // Allow up to 2 translucent surface crossings (e.g., glossy IGMH/ESP outer shell) before opaque atoms
        for (var layer: u32 = 0u; layer < 3u; layer = layer + 1u) {
            let hit = trace_scene(cur_ro, cur_rd, 0.002, 1e20, false);
            if (!hit.hit) {
                break;
            }
            hit_any = true;
            let view_d = -cur_rd;
            let n = select(-hit.normal, hit.normal, dot(hit.normal, view_d) >= 0.0);

            if (hit.alpha < 0.96) {
                // Glossy / EdgyGlass volumetric isosurface shading + continue ray inside
                let ndotv = max(dot(n, view_d), 0.0);
                let fresnel = pow(1.0 - ndotv, 2.3);
                let ndotl = max(dot(n, key_l), 0.0);
                let hv = normalize(key_l + view_d);
                let spec_s = pow(max(dot(n, hv), 0.0), 88.0) * 0.50 * spec_strength;
                let surf_col = hit.color * (0.42 + ndotl * 0.58)
                    + vec3<f32>(0.98, 0.99, 1.0) * (spec_s + fresnel * 0.14);
                let eff_a = clamp(hit.alpha * (0.76 + 0.45 * fresnel), 0.08, 0.95);
                sample_radiance = sample_radiance + transmit * eff_a * surf_col;
                transmit = transmit * (1.0 - eff_a);
                if (transmit < 0.03) {
                    break;
                }
                cur_ro = hit.pos + cur_rd * 0.006;
                continue;
            }

            // Opaque hit: direct soft area-light shadow + multi-bounce diffuse GI (true AO + inter-reflection)
            var throughput = vec3<f32>(transmit);
            var b_pos = hit.pos;
            var b_n = n;
            var b_albedo = hit.color;
            var b_mat = hit.mat_type;
            var b_view = view_d;

            for (var bounce: u32 = 0u; bounce < max_bounces; bounce = bounce + 1u) {
                // 1. Soft area light shadow ray
                let disk = sample_disk(pcg_next(&rng), pcg_next(&rng)) * light_soft;
                let shadow_dir = normalize(key_l + key_onb[0] * disk.x + key_onb[1] * disk.y);
                let ndotl = max(dot(b_n, shadow_dir), 0.0);
                if (ndotl > 0.0) {
                    let occluded = trace_shadow_occluded(b_pos + b_n * 0.004, shadow_dir);
                    if (!occluded) {
                        let hv = normalize(shadow_dir + b_view);
                        let ndoth = max(dot(b_n, hv), 0.0);
                        var spec = 0.0;
                        if (b_mat == 1u) {
                            // Glossy metallic/ceramic
                            spec = pow(ndoth, 72.0) * (0.45 * spec_strength);
                        } else {
                            // AOChalky velvety satin micro-highlight
                            spec = pow(ndoth, 22.0) * (0.06 * spec_strength);
                        }
                        sample_radiance = sample_radiance
                            + throughput * (b_albedo * ndotl * direct_power + vec3<f32>(spec * direct_power));
                    }
                }

                // 2. Cosine-weighted hemisphere indirect GI / AO bounce
                let bounce_dir = sample_cosine_hemisphere(b_n, pcg_next(&rng), pcg_next(&rng));
                let next_hit = trace_scene(b_pos + b_n * 0.004, bounce_dir, 0.002, 1e20, true);
                throughput = throughput * b_albedo;
                if (!next_hit.hit) {
                    sample_radiance = sample_radiance + throughput * env_dome_radiance(bounce_dir);
                    break;
                }
                b_pos = next_hit.pos;
                b_view = -bounce_dir;
                b_n = select(-next_hit.normal, next_hit.normal, dot(next_hit.normal, b_view) >= 0.0);
                b_albedo = next_hit.color;
                b_mat = next_hit.mat_type;
            }
            transmit = 0.0;
            break;
        }

        if (hit_any) {
            let coverage = 1.0 - transmit;
            // For opaque background, blend any partial translucency with bg_color;
            // For transparent background, accumulate straight-premultiplied coverage separately
            if (u.bg_color.w > 0.5) {
                sum_rgb = sum_rgb + sample_radiance;
                sum_alpha = sum_alpha + coverage;
            } else {
                sum_rgb = sum_rgb + sample_radiance + transmit * u.bg_color.rgb;
                sum_alpha = sum_alpha + 1.0;
            }
        } else if (u.bg_color.w <= 0.5) {
            sum_rgb = sum_rgb + u.bg_color.rgb;
            sum_alpha = sum_alpha + 1.0;
        }
    }

    accum[pix_idx] = vec4<f32>(sum_rgb, sum_alpha);
}
