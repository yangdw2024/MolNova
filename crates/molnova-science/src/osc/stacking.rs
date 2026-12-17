//! OSC π-π Stacking Analysis with Spatial Neighbor Grid & User Templates (P5-12)
//!
//! 共轭芳环 π-π 堆叠分析：
//! - 支持用户按残基名与原子名模板定义芳环 (`RingTemplate`)
//! - 计算环平面 Newell 法线、质心间距（含 PBC 最小镜像校正）、无符号法线夹角 [0°, 90°]、面面间距与侧向滑移偏移
//! - 采用三维空间邻域网格（含周期盒边界环绕）替代 O(N²) 全量两两比较
//! - 全部判定阈值可由 UI 调整并完整记入输出报告 (`applied_params`)，不写死为科学定论
//! - 环几何退化（<3 原子、共线、重合或非有限坐标）返回明确 `OscError::DegenerateRing`

use super::classification::{OscComponentType, OscError};
use super::pi_stacking::{AromaticRing, PiStackingPair, PiStackingParams, PiStackingType};
use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 用户可配置的芳环提取模板（按残基名与组成环的原子名列表选择）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingTemplate {
    pub name: String,
    /// 匹配的残基名称（大小写不敏感，支持全名或前缀）
    pub residue_pattern: String,
    /// 构成该芳环的原子名列表（按环周顺序，至少 3 个原子）
    pub atom_names: Vec<String>,
    pub component_type: OscComponentType,
}

/// 带空间网格统计与已应用阈值记录的 π-π 堆叠分析报告（P5-12 契约）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiStackingGridReport {
    pub total_rings_analyzed: usize,
    pub stacking_pairs: Vec<PiStackingPair>,
    pub face_to_face_count: usize,
    pub edge_to_face_count: usize,
    pub average_face_distance: f64,
    /// 本次分析实际使用的阈值参数（供 UI 展示与报告溯源）
    pub applied_params: PiStackingParams,
    /// 空间邻域网格占用的单元格数量
    pub spatial_grid_cells_used: usize,
    /// 空间网格实际评估的候选对数（远小于 N*(N-1)/2）
    pub candidate_pairs_checked: usize,
    pub units: String,
    pub method: String,
    pub source_hash: String,
}

/// 严格校验并构造芳环几何（共线/重合/非有限坐标/<3 原子显式返回 `OscError::DegenerateRing`）
pub fn build_ring_checked(
    ring_id: usize,
    atom_indices: &[usize],
    mol: &Molecule,
    component_type: OscComponentType,
) -> Result<AromaticRing, OscError> {
    if atom_indices.len() < 3 {
        return Err(OscError::DegenerateRing(format!(
            "Ring {} requires at least 3 atoms, got {}",
            ring_id,
            atom_indices.len()
        )));
    }
    for &idx in atom_indices {
        if idx >= mol.atoms.len() {
            return Err(OscError::DegenerateRing(format!(
                "Ring {} atom index {} out of bounds ({})",
                ring_id,
                idx,
                mol.atoms.len()
            )));
        }
        let coords = [
            mol.atoms.positions[idx * 3],
            mol.atoms.positions[idx * 3 + 1],
            mol.atoms.positions[idx * 3 + 2],
        ];
        if !coords.iter().all(|v| v.is_finite()) {
            return Err(OscError::DegenerateRing(format!(
                "Ring {} contains non-finite coordinate at atom {}",
                ring_id, idx
            )));
        }
    }
    AromaticRing::from_indices(ring_id, atom_indices, mol, component_type)
}

/// 按用户配置的残基/原子名模板从分子中提取全部芳环实例
pub fn extract_rings_by_templates(
    mol: &Molecule,
    templates: &[RingTemplate],
) -> Result<Vec<AromaticRing>, OscError> {
    if mol.atoms.is_empty() {
        return Err(OscError::EmptyMolecule);
    }
    if templates.is_empty() {
        return Err(OscError::MissingRules(
            "No user-configured RingTemplate definitions provided".to_string(),
        ));
    }

    // 按残基索引聚合原子索引（有序存储保证确定性）
    let mut residue_atoms: HashMap<i32, Vec<usize>> = HashMap::new();
    let mut residue_order: Vec<i32> = Vec::new();
    for (i, &r_idx) in mol
        .atoms
        .residue_indices
        .iter()
        .enumerate()
        .take(mol.atoms.len())
    {
        if !residue_atoms.contains_key(&r_idx) {
            residue_order.push(r_idx);
        }
        residue_atoms.entry(r_idx).or_default().push(i);
    }

    let mut rings = Vec::new();
    let mut next_ring_id = 0usize;

    for r_idx in residue_order {
        let Some(res_key) = mol.residues.get(r_idx) else {
            continue;
        };
        let res_name_lower = res_key.res_name.trim().to_ascii_lowercase();
        let atoms_in_res = &residue_atoms[&r_idx];

        for tmpl in templates {
            let pat = tmpl.residue_pattern.trim().to_ascii_lowercase();
            if pat.is_empty() || !(res_name_lower == pat || res_name_lower.starts_with(&pat)) {
                continue;
            }
            if tmpl.atom_names.len() < 3 {
                return Err(OscError::DegenerateRing(format!(
                    "RingTemplate '{}' must specify at least 3 atom names",
                    tmpl.name
                )));
            }

            let mut matched_indices = Vec::with_capacity(tmpl.atom_names.len());
            for wanted_name in &tmpl.atom_names {
                let wanted_lower = wanted_name.trim().to_ascii_lowercase();
                if let Some(&atom_idx) = atoms_in_res.iter().find(|&&ai| {
                    mol.atom_names
                        .get(mol.atoms.name_indices[ai])
                        .map(|n| n.trim().to_ascii_lowercase() == wanted_lower)
                        .unwrap_or(false)
                }) {
                    matched_indices.push(atom_idx);
                }
            }

            if matched_indices.len() == tmpl.atom_names.len() {
                let ring =
                    build_ring_checked(next_ring_id, &matched_indices, mol, tmpl.component_type)?;
                rings.push(ring);
                next_ring_id += 1;
            }
        }
    }

    Ok(rings)
}

#[inline]
fn wrap_coord(v: f64, l: f64) -> f64 {
    let m = v % l;
    if m < 0.0 { m + l } else { m }
}

/// 基于三维空间邻域网格（支持 PBC 边界环绕）的 π-π 堆叠分析，杜绝 O(N²) 全体系两两扫描
pub fn pi_stacking_with_grid(
    mol: &Molecule,
    rings: &[AromaticRing],
    params: &PiStackingParams,
) -> Result<PiStackingGridReport, OscError> {
    if !params.max_centroid_distance.is_finite()
        || params.max_centroid_distance <= 0.0
        || !params.max_face_distance.is_finite()
        || params.max_face_distance <= 0.0
        || !params.max_lateral_offset.is_finite()
        || params.max_lateral_offset < 0.0
        || !params.parallel_angle_cutoff.is_finite()
        || !(0.0..=90.0).contains(&params.parallel_angle_cutoff)
    {
        return Err(OscError::CalculationError(
            "Invalid PiStackingParams cutoff values".to_string(),
        ));
    }

    // 校验所有环法线有效（防退化或非有限法线绕过）
    for r in rings {
        let n_len =
            (r.normal[0] * r.normal[0] + r.normal[1] * r.normal[1] + r.normal[2] * r.normal[2])
                .sqrt();
        if !n_len.is_finite() || n_len < 1e-6 || !r.centroid.iter().all(|v| v.is_finite()) {
            return Err(OscError::DegenerateRing(format!(
                "Ring {} has degenerate or non-finite normal/centroid",
                r.ring_id
            )));
        }
    }

    let ring_count = rings.len();
    let source_hash = mol
        .source_sha256
        .clone()
        .unwrap_or_else(|| "unhashed".to_string());

    if ring_count < 2 {
        return Ok(PiStackingGridReport {
            total_rings_analyzed: ring_count,
            stacking_pairs: Vec::new(),
            face_to_face_count: 0,
            edge_to_face_count: 0,
            average_face_distance: 0.0,
            applied_params: params.clone(),
            spatial_grid_cells_used: ring_count,
            candidate_pairs_checked: 0,
            units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
            method: "spatial_neighbor_grid_pbc_newell_normal".to_string(),
            source_hash,
        });
    }

    let box_size = mol
        .cell
        .as_ref()
        .filter(|c| c.a > 1e-4 && c.b > 1e-4 && c.c > 1e-4)
        .map(|c| [c.a, c.b, c.c]);

    let cell_size = params.max_centroid_distance.max(1.0);
    let pbc_dims = box_size.map(|[lx, ly, lz]| {
        [
            ((lx / cell_size).floor() as i32).max(1),
            ((ly / cell_size).floor() as i32).max(1),
            ((lz / cell_size).floor() as i32).max(1),
        ]
    });

    let cell_key = |c: [f64; 3]| -> (i32, i32, i32) {
        if let (Some([lx, ly, lz]), Some([nx, ny, nz])) = (box_size, pbc_dims) {
            let cx = ((wrap_coord(c[0], lx) / lx) * (nx as f64)).floor() as i32;
            let cy = ((wrap_coord(c[1], ly) / ly) * (ny as f64)).floor() as i32;
            let cz = ((wrap_coord(c[2], lz) / lz) * (nz as f64)).floor() as i32;
            (cx.rem_euclid(nx), cy.rem_euclid(ny), cz.rem_euclid(nz))
        } else {
            (
                (c[0] / cell_size).floor() as i32,
                (c[1] / cell_size).floor() as i32,
                (c[2] / cell_size).floor() as i32,
            )
        }
    };

    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    let mut ring_cells = Vec::with_capacity(ring_count);
    for (idx, r) in rings.iter().enumerate() {
        let key = cell_key(r.centroid);
        grid.entry(key).or_default().push(idx);
        ring_cells.push(key);
    }

    let mut pairs = Vec::new();
    let mut face_to_face_count = 0usize;
    let mut edge_to_face_count = 0usize;
    let mut sum_face_dist = 0.0f64;
    let mut candidate_pairs_checked = 0usize;

    for i in 0..ring_count {
        let r1 = &rings[i];
        let (gx, gy, gz) = ring_cells[i];

        // 收集去重后的 27 个邻域格索引（防周期盒维度 < 3 时同一格子被重复扫描）
        let mut visited_cells: Vec<(i32, i32, i32)> = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let nk = if let Some([nx, ny, nz]) = pbc_dims {
                        (
                            (gx + dx).rem_euclid(nx),
                            (gy + dy).rem_euclid(ny),
                            (gz + dz).rem_euclid(nz),
                        )
                    } else {
                        (gx + dx, gy + dy, gz + dz)
                    };
                    if !visited_cells.contains(&nk) {
                        visited_cells.push(nk);
                    }
                }
            }
        }

        for nk in visited_cells {
            let Some(bucket) = grid.get(&nk) else {
                continue;
            };
            for &j in bucket {
                if j <= i {
                    continue;
                }
                candidate_pairs_checked += 1;
                let r2 = &rings[j];

                let mut dx = r2.centroid[0] - r1.centroid[0];
                let mut dy = r2.centroid[1] - r1.centroid[1];
                let mut dz = r2.centroid[2] - r1.centroid[2];
                if let Some([lx, ly, lz]) = box_size {
                    dx -= (dx / lx).round() * lx;
                    dy -= (dy / ly).round() * ly;
                    dz -= (dz / lz).round() * lz;
                }

                let d_cen = (dx * dx + dy * dy + dz * dz).sqrt();
                if d_cen > params.max_centroid_distance || d_cen < 0.1 {
                    continue;
                }

                // 法线无符号夹角：严格取 |n1 · n2| -> [0.0, 90.0]°
                let dot_abs = (r1.normal[0] * r2.normal[0]
                    + r1.normal[1] * r2.normal[1]
                    + r1.normal[2] * r2.normal[2])
                    .abs()
                    .clamp(0.0, 1.0);
                let angle_deg = dot_abs.acos().to_degrees();

                let proj1 = (dx * r1.normal[0] + dy * r1.normal[1] + dz * r1.normal[2]).abs();
                let proj2 = (dx * r2.normal[0] + dy * r2.normal[1] + dz * r2.normal[2]).abs();
                let d_face = 0.5 * (proj1 + proj2);
                let d_offset = (d_cen * d_cen - d_face * d_face).max(0.0).sqrt();

                if angle_deg <= params.parallel_angle_cutoff
                    && d_face <= params.max_face_distance
                    && d_offset <= params.max_lateral_offset
                {
                    pairs.push(PiStackingPair {
                        ring_i: r1.ring_id,
                        ring_j: r2.ring_id,
                        centroid_distance: d_cen,
                        face_distance: d_face,
                        lateral_offset: d_offset,
                        angle_degrees: angle_deg,
                        stacking_type: PiStackingType::FaceToFace,
                    });
                    face_to_face_count += 1;
                    sum_face_dist += d_face;
                } else if (60.0..=90.0).contains(&angle_deg)
                    && d_cen <= params.max_centroid_distance
                {
                    pairs.push(PiStackingPair {
                        ring_i: r1.ring_id,
                        ring_j: r2.ring_id,
                        centroid_distance: d_cen,
                        face_distance: d_face,
                        lateral_offset: d_offset,
                        angle_degrees: angle_deg,
                        stacking_type: PiStackingType::EdgeToFace,
                    });
                    edge_to_face_count += 1;
                }
            }
        }
    }

    let average_face_distance = if face_to_face_count > 0 {
        sum_face_dist / (face_to_face_count as f64)
    } else {
        0.0
    };

    Ok(PiStackingGridReport {
        total_rings_analyzed: ring_count,
        stacking_pairs: pairs,
        face_to_face_count,
        edge_to_face_count,
        average_face_distance,
        applied_params: params.clone(),
        spatial_grid_cells_used: grid.len(),
        candidate_pairs_checked,
        units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
        method: "spatial_neighbor_grid_pbc_newell_normal".to_string(),
        source_hash,
    })
}

#[cfg(test)]
mod verify_p5_12_stacking_tests {
    use super::*;
    use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
    use molnova_core::molecule::UnitCell;
    use molnova_render::camera::Camera;
    use molnova_render::context::RenderContext;
    use molnova_render::pipelines::{SphereInstance, SpherePipeline};
    use molnova_render::renderer::DepthTarget;
    use molnova_render::screenshot::save_texture_rgba8_png;
    use wgpu::util::DeviceExt;

    fn push_benzene_ring(
        mol: &mut Molecule,
        buf: &mut AtomBuffer,
        chain_idx: i8,
        res_seq: i32,
        res_name: &str,
        center: [f64; 3],
        reverse_winding: bool,
    ) {
        let r_idx = mol.residues.intern(chain_idx, res_seq, ' ', res_name);
        let carbon = ElementIndex::from_symbol("C");
        for k in 0..6 {
            let idx = if reverse_winding { (6 - k) % 6 } else { k };
            let ang = (idx as f64) * std::f64::consts::PI / 3.0;
            let pos = [
                center[0] + 1.4 * ang.cos(),
                center[1] + 1.4 * ang.sin(),
                center[2],
            ];
            let aname = mol.atom_names.intern(&format!("C{}", k + 1));
            buf.push(PositionAngstrom(pos), carbon, aname, r_idx, chain_idx)
                .expect("push ring carbon");
        }
    }

    #[test]
    fn verify_p5_12_parallel_rings_3_5a_pbc_templates_and_degenerate_error() {
        let mut mol = Molecule {
            name: "OSC_PiStacking_Golden".to_string(),
            source_sha256: Some("sha256_p5_12_golden_rings".to_string()),
            ..Default::default()
        };
        let ch = mol.chains.intern("A");
        let mut buf = AtomBuffer::new(30);

        // 对 1：两个平行苯环，精确间距 3.5 Å（反绕序测试法线符号绝对夹角）
        push_benzene_ring(&mut mol, &mut buf, ch, 1, "PM6", [5.0, 5.0, 10.0], false);
        push_benzene_ring(&mut mol, &mut buf, ch, 2, "Y6", [5.0, 5.0, 13.5], true);

        // 对 2：跨越 30 Å 周期盒边界的平行苯环 (z = 0.5 与 z = 27.0 -> PBC 间距 3.5 Å)
        push_benzene_ring(&mut mol, &mut buf, ch, 3, "PM6", [20.0, 20.0, 0.5], false);
        push_benzene_ring(&mut mol, &mut buf, ch, 4, "Y6", [20.0, 20.0, 27.0], false);

        // 远端孤立环（不应与前两对产生堆叠，并验证空间网格跳过远距候选对）
        push_benzene_ring(&mut mol, &mut buf, ch, 5, "Y6", [15.0, 5.0, 15.0], false);

        mol.atoms = buf;
        mol.cell = UnitCell::from_pdb_cryst1(30.0, 30.0, 30.0, 90.0, 90.0, 90.0);

        let templates = vec![
            RingTemplate {
                name: "PM6_Core".to_string(),
                residue_pattern: "PM6".to_string(),
                atom_names: ["C1", "C2", "C3", "C4", "C5", "C6"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                component_type: OscComponentType::Donor,
            },
            RingTemplate {
                name: "Y6_Core".to_string(),
                residue_pattern: "Y6".to_string(),
                atom_names: ["C1", "C2", "C3", "C4", "C5", "C6"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                component_type: OscComponentType::Acceptor,
            },
        ];

        let rings = extract_rings_by_templates(&mol, &templates).expect("extract template rings");
        assert_eq!(rings.len(), 5);

        let params = PiStackingParams {
            max_centroid_distance: 5.5,
            max_face_distance: 4.2,
            max_lateral_offset: 2.0,
            parallel_angle_cutoff: 25.0,
        };
        let report = pi_stacking_with_grid(&mol, &rings, &params).expect("grid pi stacking");
        assert_eq!(report.total_rings_analyzed, 5);
        assert_eq!(
            report.face_to_face_count, 2,
            "Must detect both 3.5 Å direct & PBC pairs"
        );
        assert_eq!(report.applied_params, params);
        assert!(
            report.candidate_pairs_checked < 10,
            "Spatial neighbor grid must avoid full O(N^2) pair checks (checked={})",
            report.candidate_pairs_checked
        );
        for p in &report.stacking_pairs {
            assert_eq!(p.stacking_type, PiStackingType::FaceToFace);
            assert!((p.centroid_distance - 3.5).abs() < 1e-6);
            assert!((p.face_distance - 3.5).abs() < 1e-6);
            assert!(
                p.angle_degrees < 1e-4,
                "Unsigned normal angle must be 0 deg"
            );
            assert!(p.lateral_offset < 1e-4);
        }

        // 阈值可调验证：收紧 max_face_distance 至 3.0 Å 后 3.5 Å 对不再计入且新阈值记入报告
        let tight = PiStackingParams {
            max_face_distance: 3.0,
            ..params
        };
        let rep_tight = pi_stacking_with_grid(&mol, &rings, &tight).expect("tight params");
        assert_eq!(rep_tight.face_to_face_count, 0);
        assert_eq!(rep_tight.applied_params.max_face_distance, 3.0);

        // 反例：共线退化环必须返回明确 DegenerateRing 错误
        let mut deg_mol = Molecule::new();
        let dch = deg_mol.chains.intern("A");
        let dres = deg_mol.residues.intern(dch, 1, ' ', "DEG");
        let mut dbuf = AtomBuffer::new(4);
        let c = ElementIndex::from_symbol("C");
        for k in 0..4 {
            let an = deg_mol.atom_names.intern(&format!("C{}", k + 1));
            dbuf.push(
                PositionAngstrom([k as f64 * 1.4, 0.0, 0.0]),
                c,
                an,
                dres,
                dch,
            )
            .expect("push collinear atom");
        }
        deg_mol.atoms = dbuf;
        let deg_err = build_ring_checked(0, &[0, 1, 2, 3], &deg_mol, OscComponentType::Donor);
        assert!(
            matches!(deg_err, Err(OscError::DegenerateRing(_))),
            "Collinear degenerate ring must return OscError::DegenerateRing"
        );
        let short_err = build_ring_checked(1, &[0, 1], &deg_mol, OscComponentType::Donor);
        assert!(matches!(short_err, Err(OscError::DegenerateRing(_))));

        // 真实 GPU 960x540 截图渲染
        render_pi_stacking_png(&mol);
    }

    fn render_pi_stacking_png(mol: &Molecule) {
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let width = 960u32;
        let height = 540u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;

        let mut spheres = Vec::new();
        for i in 0..mol.atoms.len() {
            let res_name = mol
                .residues
                .get(mol.atoms.residue_indices[i])
                .map(|r| r.res_name.as_str())
                .unwrap_or("");
            let color = if res_name == "PM6" {
                [0.95, 0.28, 0.48, 1.0]
            } else {
                [0.20, 0.78, 0.96, 1.0]
            };
            spheres.push(SphereInstance {
                center: [
                    mol.atoms.positions[i * 3] as f32,
                    mol.atoms.positions[i * 3 + 1] as f32,
                    mol.atoms.positions[i * 3 + 2] as f32,
                ],
                radius: 0.75,
                color,
            });
        }
        let mut sphere_bytes =
            Vec::with_capacity(spheres.len() * std::mem::size_of::<SphereInstance>());
        for s in &spheres {
            for v in s
                .center
                .iter()
                .chain(std::iter::once(&s.radius))
                .chain(s.color.iter())
            {
                sphere_bytes.extend_from_slice(&v.to_ne_bytes());
            }
        }
        let sphere_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_12_spheres"),
                contents: &sphere_bytes,
                usage: wgpu::BufferUsages::VERTEX,
            });

        let mut cam = Camera::new();
        cam.aspect = width as f32 / height as f32;
        cam.fit_bounds([2.0, 2.0, 8.0], [8.0, 8.0, 16.0]);
        cam.orbit(0.75, 0.32);
        let uniforms = cam.build_uniforms();
        let mut cam_bytes = Vec::with_capacity(std::mem::size_of_val(&uniforms));
        for v in uniforms
            .view_proj
            .iter()
            .chain(uniforms.view.iter())
            .chain(uniforms.proj.iter())
            .chain(uniforms.camera_pos.iter())
            .chain(
                [
                    uniforms.near,
                    uniforms.far,
                    uniforms.radius_scale,
                    uniforms._pad1[0],
                    uniforms._pad1[1],
                ]
                .iter(),
            )
        {
            cam_bytes.extend_from_slice(&v.to_ne_bytes());
        }
        cam_bytes.resize(std::mem::size_of_val(&uniforms), 0);
        let cam_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_12_cam"),
                contents: &cam_bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });

        let pipe = SpherePipeline::new(&ctx.device, format, Some(DepthTarget::FORMAT));
        let exp_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_12_exp_buf"),
                contents: &[0u8; std::mem::size_of::<molnova_render::camera::ExplorerUniforms>()],
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p5_12_bg"),
            layout: &pipe.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: exp_buf.as_entire_binding(),
                },
            ],
        });
        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("p5_12_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = DepthTarget::new(&ctx.device, width, height);

        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("p5_12_enc"),
            });
        {
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p5_12_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.06,
                            g: 0.08,
                            b: 0.13,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&pipe.pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.set_vertex_buffer(0, sphere_buf.slice(..));
            rpass.draw(0..6, 0..spheres.len() as u32);
        }
        ctx.queue.submit(Some(enc.finish()));

        let out_path = std::env::temp_dir().join("molnova_p5_12_scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &color_tex,
            width,
            height,
            &out_path,
        )
        .expect("save P5-12 GPU screenshot");
        assert!(out_path.exists());
    }
}
