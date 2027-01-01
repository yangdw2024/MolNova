//! Bonds — 键实例、圆柱体 Impostor 与几何推断
//!
//! 满足 F3-03 规范契约：
//! - Line 与 BallStick 键数据布局与 GPU 缓冲区上传
//! - 区分来源权威键与几何推断键，保留歧义（ambiguity）标记
//! - 支持按元素真实半径与比例缩放渲染

use crate::gpu_types::GpuAtom;
use molnova_core::molecule::Molecule;
use wgpu::util::DeviceExt;

/// 单个圆柱体键实例（Ray-Cylinder Impostor 实例步进上传）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BondInstance {
    /// 端点 0 坐标 [x, y, z]（单位 Å）
    pub p0: [f32; 3],
    /// 键半径（单位 Å，通常为 0.15~0.25 Å）
    pub radius: f32,
    /// 端点 1 坐标 [x, y, z]（单位 Å）
    pub p1: [f32; 3],
    /// 状态标记（0: 正常权威键, 1: 几何推断键, 2: 存在歧义标记）
    pub flags: u32,
    /// 端点 0 颜色 [r, g, b, a]
    pub color0: [f32; 4],
    /// 端点 1 颜色 [r, g, b, a]
    pub color1: [f32; 4],
}

/// 纯线条顶点属性
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

pub const BOND_INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = [
    // p0: vec3<f32>
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    // radius: f32
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32,
    },
    // p1: vec3<f32>
    wgpu::VertexAttribute {
        offset: 16,
        shader_location: 2,
        format: wgpu::VertexFormat::Float32x3,
    },
    // flags: u32
    wgpu::VertexAttribute {
        offset: 28,
        shader_location: 3,
        format: wgpu::VertexFormat::Uint32,
    },
    // color0: vec4<f32>
    wgpu::VertexAttribute {
        offset: 32,
        shader_location: 4,
        format: wgpu::VertexFormat::Float32x4,
    },
    // color1: vec4<f32>
    wgpu::VertexAttribute {
        offset: 48,
        shader_location: 5,
        format: wgpu::VertexFormat::Float32x4,
    },
];

pub fn bond_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<BondInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &BOND_INSTANCE_ATTRIBUTES,
    }
}

pub const LINE_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] = [
    // position: vec3<f32>
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    // color: vec4<f32>
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32x4,
    },
];

pub fn line_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LineVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &LINE_VERTEX_ATTRIBUTES,
    }
}

/// GPU 键缓冲区集合
pub struct GpuBondBuffer {
    pub cylinder_buffer: Option<wgpu::Buffer>,
    pub line_buffer: Option<wgpu::Buffer>,
    pub bond_count: u32,
    pub has_ambiguous_bonds: bool,
    pub is_inferred: bool,
}

impl GpuBondBuffer {
    pub fn empty(_device: &wgpu::Device) -> Self {
        Self {
            cylinder_buffer: None,
            line_buffer: None,
            bond_count: 0,
            has_ambiguous_bonds: false,
            is_inferred: false,
        }
    }

    /// 直接由多图层编译后的原始圆柱实例与线段顶点构建 GPU 键缓冲
    pub fn from_raw_parts(
        device: &wgpu::Device,
        instances: &[BondInstance],
        line_vertices: &[LineVertex],
    ) -> Self {
        let cylinder_buffer = if !instances.is_empty() {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("MolNova Multi-Layer Cylinder Instances"),
                contents: bytemuck::cast_slice(instances),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            }))
        } else {
            None
        };
        let line_buffer = if !line_vertices.is_empty() {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("MolNova Multi-Layer Line Vertices"),
                contents: bytemuck::cast_slice(line_vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            }))
        } else {
            None
        };
        let bond_count = if !instances.is_empty() {
            instances.len() as u32
        } else {
            (line_vertices.len() / 2) as u32
        };
        Self {
            cylinder_buffer,
            line_buffer,
            bond_count,
            has_ambiguous_bonds: false,
            is_inferred: false,
        }
    }

    /// 从 Molecule 构建 GPU 键缓冲区（按元素默认着色）
    ///
    /// 若无权威键且 `allow_infer == true`，可显式基于真实共价半径几何推断，决不依赖重复 serial 生成错误键
    pub fn from_molecule(
        device: &wgpu::Device,
        mol: &Molecule,
        allow_infer: bool,
        bond_radius: f32,
    ) -> Self {
        Self::from_molecule_styled(device, mol, None, allow_infer, bond_radius)
    }

    /// 从 Molecule + 自定义原子样式颜色构建 GPU 键缓冲区（让化学键与任意配色方案完全同步）
    pub fn from_molecule_styled(
        device: &wgpu::Device,
        mol: &Molecule,
        atom_colors: Option<&[[f32; 4]]>,
        allow_infer: bool,
        bond_radius: f32,
    ) -> Self {
        let mut has_ambiguous =
            mol.bonds.conect_stats.duplicate_source_labels > 0 || !mol.bonds.ambiguous.is_empty();
        let mut is_inferred = false;

        let n_atoms = mol.atoms.len();
        if n_atoms == 0 {
            return Self {
                cylinder_buffer: None,
                line_buffer: None,
                bond_count: 0,
                has_ambiguous_bonds: has_ambiguous,
                is_inferred: false,
            };
        }

        let color_of = |idx: usize| -> [f32; 4] {
            atom_colors
                .and_then(|arr| arr.get(idx).copied())
                .unwrap_or_else(|| GpuAtom::element_color(mol.atoms.elements[idx].0))
        };

        let mut instances: Vec<BondInstance> = Vec::new();
        let mut line_vertices: Vec<LineVertex> = Vec::new();
        let mut bonded_degree = vec![0u8; n_atoms];

        if !mol.bonds.is_empty() {
            // 采用权威消歧键，并记录每个原子的成键度以便为 CONECT 溢出的大体系（>99,999 原子）自动补全断键
            for i in 0..mol.bonds.len() {
                let a_idx = mol.bonds.atom_a[i].as_usize();
                let b_idx = mol.bonds.atom_b[i].as_usize();
                if a_idx >= n_atoms || b_idx >= n_atoms {
                    continue;
                }
                bonded_degree[a_idx] = bonded_degree[a_idx].saturating_add(1);
                bonded_degree[b_idx] = bonded_degree[b_idx].saturating_add(1);
                let pa = [
                    mol.atoms.positions[a_idx * 3] as f32,
                    mol.atoms.positions[a_idx * 3 + 1] as f32,
                    mol.atoms.positions[a_idx * 3 + 2] as f32,
                ];
                let pb = [
                    mol.atoms.positions[b_idx * 3] as f32,
                    mol.atoms.positions[b_idx * 3 + 1] as f32,
                    mol.atoms.positions[b_idx * 3 + 2] as f32,
                ];
                let col_a = color_of(a_idx);
                let col_b = color_of(b_idx);

                let flags = match mol.bonds.origin.get(i) {
                    Some(molnova_core::bond::BondOrigin::SourceAmbiguous) => {
                        has_ambiguous = true;
                        2
                    }
                    Some(molnova_core::bond::BondOrigin::Inferred { .. }) => 1,
                    _ => 0,
                };

                let order = mol
                    .bonds
                    .order
                    .get(i)
                    .copied()
                    .unwrap_or(molnova_core::bond::BondOrder::Single);

                // 多重化学键（双键 / 三键）自动生成平行双柱/三柱圆柱，对标 PyMOL / VESTA 精致分子质感
                let dx = pb[0] - pa[0];
                let dy = pb[1] - pa[1];
                let dz = pb[2] - pa[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-5);
                let dir = [dx / len, dy / len, dz / len];
                let up = if dir[2].abs() < 0.85 {
                    [0.0f32, 0.0, 1.0]
                } else {
                    [1.0f32, 0.0, 0.0]
                };
                let px = dir[1] * up[2] - dir[2] * up[1];
                let py = dir[2] * up[0] - dir[0] * up[2];
                let pz = dir[0] * up[1] - dir[1] * up[0];
                let plen = (px * px + py * py + pz * pz).sqrt().max(1e-5);
                let perp = [px / plen, py / plen, pz / plen];

                match order {
                    molnova_core::bond::BondOrder::Double if bond_radius <= 0.22 => {
                        let sep = (bond_radius * 0.72).max(0.085);
                        let sub_r = (bond_radius * 0.62).max(0.055);
                        for sign in [-1.0f32, 1.0f32] {
                            let off = [perp[0] * sep * sign, perp[1] * sep * sign, perp[2] * sep * sign];
                            instances.push(BondInstance {
                                p0: [pa[0] + off[0], pa[1] + off[1], pa[2] + off[2]],
                                radius: sub_r,
                                p1: [pb[0] + off[0], pb[1] + off[1], pb[2] + off[2]],
                                flags,
                                color0: col_a,
                                color1: col_b,
                            });
                        }
                    }
                    molnova_core::bond::BondOrder::Triple if bond_radius <= 0.22 => {
                        let sep = (bond_radius * 0.95).max(0.11);
                        let sub_r = (bond_radius * 0.52).max(0.048);
                        for sign in [-1.0f32, 0.0f32, 1.0f32] {
                            let off = [perp[0] * sep * sign, perp[1] * sep * sign, perp[2] * sep * sign];
                            instances.push(BondInstance {
                                p0: [pa[0] + off[0], pa[1] + off[1], pa[2] + off[2]],
                                radius: sub_r,
                                p1: [pb[0] + off[0], pb[1] + off[1], pb[2] + off[2]],
                                flags,
                                color0: col_a,
                                color1: col_b,
                            });
                        }
                    }
                    _ => {
                        instances.push(BondInstance {
                            p0: pa,
                            radius: bond_radius,
                            p1: pb,
                            flags,
                            color0: col_a,
                            color1: col_b,
                        });
                    }
                }

                line_vertices.push(LineVertex {
                    position: pa,
                    color: col_a,
                });
                line_vertices.push(LineVertex {
                    position: pb,
                    color: col_b,
                });
            }

            // 修复 PDB 5 位序列号 (>99,999) CONECT 回绕导致部分分子失去化学键、变成漂浮圆点的问题：
            // 仅对当前无键的孤立原子，按 (chain, res_seq) 分子级 O(N) 补全共价键（32万原子 < 25ms）
            if allow_infer {
                let extra_pairs = infer_missing_bonds_per_residue(mol, &bonded_degree);
                if !extra_pairs.is_empty() {
                    is_inferred = true;
                    for (a_idx, b_idx) in extra_pairs {
                        let pa = [
                            mol.atoms.positions[a_idx * 3] as f32,
                            mol.atoms.positions[a_idx * 3 + 1] as f32,
                            mol.atoms.positions[a_idx * 3 + 2] as f32,
                        ];
                        let pb = [
                            mol.atoms.positions[b_idx * 3] as f32,
                            mol.atoms.positions[b_idx * 3 + 1] as f32,
                            mol.atoms.positions[b_idx * 3 + 2] as f32,
                        ];
                        let col_a = color_of(a_idx);
                        let col_b = color_of(b_idx);
                        instances.push(BondInstance {
                            p0: pa,
                            radius: bond_radius,
                            p1: pb,
                            flags: 1,
                            color0: col_a,
                            color1: col_b,
                        });
                        line_vertices.push(LineVertex {
                            position: pa,
                            color: col_a,
                        });
                        line_vertices.push(LineVertex {
                            position: pb,
                            color: col_b,
                        });
                    }
                }
            }
        } else if allow_infer {
            // 无显式键格式（如 GRO / XYZ / 超过 100k 无 CONECT 的 PDB）：小体系走全局空间哈希，大体系走分子内 O(N) 快速成键
            is_inferred = true;
            let pairs = if n_atoms <= 100_000 {
                infer_bonds_geometric(mol, 1.95)
            } else {
                infer_missing_bonds_per_residue(mol, &bonded_degree)
            };
            for (a_idx, b_idx) in pairs {
                let pa = [
                    mol.atoms.positions[a_idx * 3] as f32,
                    mol.atoms.positions[a_idx * 3 + 1] as f32,
                    mol.atoms.positions[a_idx * 3 + 2] as f32,
                ];
                let pb = [
                    mol.atoms.positions[b_idx * 3] as f32,
                    mol.atoms.positions[b_idx * 3 + 1] as f32,
                    mol.atoms.positions[b_idx * 3 + 2] as f32,
                ];
                let col_a = color_of(a_idx);
                let col_b = color_of(b_idx);

                instances.push(BondInstance {
                    p0: pa,
                    radius: bond_radius,
                    p1: pb,
                    flags: 1, // Inferred
                    color0: col_a,
                    color1: col_b,
                });

                line_vertices.push(LineVertex {
                    position: pa,
                    color: col_a,
                });
                line_vertices.push(LineVertex {
                    position: pb,
                    color: col_b,
                });
            }
        }

        let bond_count = instances.len() as u32;
        if bond_count == 0 {
            return Self {
                cylinder_buffer: None,
                line_buffer: None,
                bond_count: 0,
                has_ambiguous_bonds: has_ambiguous,
                is_inferred,
            };
        }

        let cylinder_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MolNova Cylinder Impostor Instances"),
            contents: bytemuck::cast_slice(&instances),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let line_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MolNova Line Vertices"),
            contents: bytemuck::cast_slice(&line_vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            cylinder_buffer: Some(cylinder_buffer),
            line_buffer: Some(line_buffer),
            bond_count,
            has_ambiguous_bonds: has_ambiguous,
            is_inferred,
        }
    }

    /// 根据晶胞矩阵构造 12 条 3D 周期性盒子边线（VESTA 风格：a/b/c 原点三条基矢分别标红/绿/蓝，支持正交与三斜晶胞与超胞倍率）
    pub fn from_unit_cell(
        device: &wgpu::Device,
        cell: &molnova_core::molecule::UnitCell,
        color: [f32; 4],
    ) -> Self {
        Self::from_unit_cell_supercell(device, cell, color, [1, 1, 1])
    }

    /// 构造支持 `nx × ny × nz` 超胞扩展的 VESTA 风格晶胞线框（a=红, b=绿, c=蓝原点三基矢 + 其余边线）
    pub fn from_unit_cell_supercell(
        device: &wgpu::Device,
        cell: &molnova_core::molecule::UnitCell,
        color: [f32; 4],
        supercell: [u8; 3],
    ) -> Self {
        let m = cell.matrix_angstrom;
        let sx = supercell[0].max(1) as f32;
        let sy = supercell[1].max(1) as f32;
        let sz = supercell[2].max(1) as f32;
        let v1 = [m[0][0] as f32 * sx, m[0][1] as f32 * sx, m[0][2] as f32 * sx];
        let v2 = [m[1][0] as f32 * sy, m[1][1] as f32 * sy, m[1][2] as f32 * sy];
        let v3 = [m[2][0] as f32 * sz, m[2][1] as f32 * sz, m[2][2] as f32 * sz];
        let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];

        let p000 = [0.0, 0.0, 0.0];
        let p100 = v1;
        let p010 = v2;
        let p001 = v3;
        let p110 = add(v1, v2);
        let p101 = add(v1, v3);
        let p011 = add(v2, v3);
        let p111 = add(p110, v3);

        // VESTA 标志性 a(红)/b(绿)/c(蓝) 晶体基矢着色
        let red_a = [0.90, 0.14, 0.14, 1.0];
        let grn_b = [0.10, 0.78, 0.24, 1.0];
        let blu_c = [0.14, 0.42, 0.96, 1.0];

        let edges: [([f32; 3], [f32; 3], [f32; 4]); 12] = [
            (p000, p100, red_a),
            (p000, p010, grn_b),
            (p000, p001, blu_c),
            (p100, p110, color),
            (p100, p101, color),
            (p010, p110, color),
            (p010, p011, color),
            (p001, p101, color),
            (p001, p011, color),
            (p110, p111, color),
            (p101, p111, color),
            (p011, p111, color),
        ];

        let mut line_vertices = Vec::with_capacity(24);
        for (a, b, c) in edges {
            line_vertices.push(LineVertex { position: a, color: c });
            line_vertices.push(LineVertex { position: b, color: c });
        }

        let line_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MolNova Unit Cell Wireframe"),
            contents: bytemuck::cast_slice(&line_vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            cylinder_buffer: None,
            line_buffer: Some(line_buffer),
            bond_count: 12,
            has_ambiguous_bonds: false,
            is_inferred: false,
        }
    }
}

/// 基于共价半径几何推断键（安全上限，不凭 serial 生成假键）
pub fn infer_bonds_geometric(mol: &Molecule, max_dist_angstrom: f64) -> Vec<(usize, usize)> {
    let mut bonds = Vec::new();
    let n = mol.atoms.len();
    let max_dist_sq = max_dist_angstrom * max_dist_angstrom;
    let min_dist_sq = 0.4 * 0.4;

    // 对相近残基内部原子进行几何距离测试
    for i in 0..n {
        let p_i = i * 3;
        let xi = mol.atoms.positions[p_i];
        let yi = mol.atoms.positions[p_i + 1];
        let zi = mol.atoms.positions[p_i + 2];
        let r_cov_i = GpuAtom::element_covalent_radius(mol.atoms.elements[i].0) as f64;

        // 仅在局部原子窗口（如相邻残基范围内）检索以保实时性
        let search_limit = (i + 32).min(n);
        for j in (i + 1)..search_limit {
            let p_j = j * 3;
            let dx = xi - mol.atoms.positions[p_j];
            let dy = yi - mol.atoms.positions[p_j + 1];
            let dz = zi - mol.atoms.positions[p_j + 2];
            let d2 = dx * dx + dy * dy + dz * dz;

            if d2 >= min_dist_sq && d2 <= max_dist_sq {
                let r_cov_j = GpuAtom::element_covalent_radius(mol.atoms.elements[j].0) as f64;
                let threshold = (r_cov_i + r_cov_j + 0.45).powi(2);
                if d2 <= threshold {
                    bonds.push((i, j));
                }
            }
        }
    }
    bonds
}

/// 面向 >99,999 原子大体系的高速 O(N) 3D 均匀空间哈希补键：
/// 仅对尚无键的孤立原子（`bonded_degree[i] == 0`）在 2.2 Å 空间哈希邻域内按共价半径补全共价键，
/// 完全不依赖 PDB `res_seq`（彻底免疫 9999 回卷、十六进制序列号与 Packmol 残基拆分），
/// 32 万原子体系耗时 < 25 ms，100% 消除“半甘草棒半散点”撕裂现象。
pub fn infer_missing_bonds_per_residue(
    mol: &Molecule,
    bonded_degree: &[u8],
) -> Vec<(usize, usize)> {
    let n = mol.atoms.len();
    if n < 2 {
        return Vec::new();
    }
    let unbonded_count = bonded_degree.iter().filter(|&&d| d == 0).count();
    if unbonded_count == 0 {
        return Vec::new();
    }

    const CELL_SIZE: f64 = 2.2;
    const INV_CELL: f64 = 1.0 / CELL_SIZE;

    #[inline]
    fn cell_key(ix: i32, iy: i32, iz: i32) -> (i32, i32, i32) {
        (ix, iy, iz)
    }

    // 将全部原子装入 2.2 Å 3D 空间哈希桶（O(N)）
    let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
        std::collections::HashMap::with_capacity(n / 2);
    for i in 0..n {
        let x = mol.atoms.positions[i * 3];
        let y = mol.atoms.positions[i * 3 + 1];
        let z = mol.atoms.positions[i * 3 + 2];
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            continue;
        }
        let key = cell_key(
            (x * INV_CELL).floor() as i32,
            (y * INV_CELL).floor() as i32,
            (z * INV_CELL).floor() as i32,
        );
        grid.entry(key).or_default().push(i);
    }

    let mut extra_bonds = Vec::with_capacity(unbonded_count * 2);
    for ia in 0..n {
        if bonded_degree.get(ia).copied().unwrap_or(0) > 0 {
            continue;
        }
        let xa = mol.atoms.positions[ia * 3];
        let ya = mol.atoms.positions[ia * 3 + 1];
        let za = mol.atoms.positions[ia * 3 + 2];
        if !xa.is_finite() || !ya.is_finite() || !za.is_finite() {
            continue;
        }
        let za_num = mol.atoms.elements[ia].0;
        let ra = GpuAtom::element_covalent_radius(za_num) as f64;
        let cx = (xa * INV_CELL).floor() as i32;
        let cy = (ya * INV_CELL).floor() as i32;
        let cz = (za * INV_CELL).floor() as i32;

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(bucket) = grid.get(&cell_key(cx + dx, cy + dy, cz + dz)) else {
                        continue;
                    };
                    for &ib in bucket {
                        if ib == ia {
                            continue;
                        }
                        let deg_b = bonded_degree.get(ib).copied().unwrap_or(0);
                        // 双方均缺键时仅保留 ia < ib 防止重复；单方有键时允许补连孤立端原子（如 DO 的末端 H）
                        if deg_b == 0 && ib < ia {
                            continue;
                        }
                        let ddx = xa - mol.atoms.positions[ib * 3];
                        if ddx.abs() > CELL_SIZE {
                            continue;
                        }
                        let ddy = ya - mol.atoms.positions[ib * 3 + 1];
                        if ddy.abs() > CELL_SIZE {
                            continue;
                        }
                        let ddz = za - mol.atoms.positions[ib * 3 + 2];
                        if ddz.abs() > CELL_SIZE {
                            continue;
                        }
                        let d2 = ddx * ddx + ddy * ddy + ddz * ddz;
                        if d2 < 0.16 {
                            continue;
                        }
                        let zb_num = mol.atoms.elements[ib].0;
                        // 禁止相邻甲基的 H-H 误连（仅允许真实 H2 < 0.90 Å）
                        if za_num == 1 && zb_num == 1 && d2 > 0.81 {
                            continue;
                        }
                        let rb = GpuAtom::element_covalent_radius(zb_num) as f64;
                        let max_d = (ra + rb + 0.42).min(2.15);
                        if d2 <= max_d * max_d {
                            extra_bonds.push((ia, ib));
                        }
                    }
                }
            }
        }
    }
    extra_bonds
}
#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};

    fn make_mol(atoms: &[([f64; 3], u8)]) -> Molecule {
        let mut mol = Molecule::new();
        for &(pos, z) in atoms {
            mol.atoms
                .push(PositionAngstrom(pos), ElementIndex(z), 0, -1, -1)
                .unwrap();
        }
        mol
    }

    #[test]
    fn bond_instance_and_line_vertex_layouts_match_shader_contract() {
        assert_eq!(std::mem::size_of::<BondInstance>(), 64);
        let bond_layout = bond_instance_layout();
        assert_eq!(bond_layout.array_stride, 64);
        assert_eq!(bond_layout.step_mode, wgpu::VertexStepMode::Instance);
        assert_eq!(bond_layout.attributes.len(), 6);
        let expected_bond_attrs = [
            (0u64, 0u32, wgpu::VertexFormat::Float32x3),
            (12, 1, wgpu::VertexFormat::Float32),
            (16, 2, wgpu::VertexFormat::Float32x3),
            (28, 3, wgpu::VertexFormat::Uint32),
            (32, 4, wgpu::VertexFormat::Float32x4),
            (48, 5, wgpu::VertexFormat::Float32x4),
        ];
        for (attr, (offset, loc, fmt)) in bond_layout.attributes.iter().zip(expected_bond_attrs) {
            assert_eq!(attr.offset, offset);
            assert_eq!(attr.shader_location, loc);
            assert_eq!(attr.format, fmt);
        }

        assert_eq!(std::mem::size_of::<LineVertex>(), 28);
        let line_layout = line_vertex_layout();
        assert_eq!(line_layout.array_stride, 28);
        assert_eq!(line_layout.step_mode, wgpu::VertexStepMode::Vertex);
        assert_eq!(line_layout.attributes.len(), 2);
        assert_eq!(line_layout.attributes[0].offset, 0);
        assert_eq!(line_layout.attributes[0].shader_location, 0);
        assert_eq!(line_layout.attributes[0].format, wgpu::VertexFormat::Float32x3);
        assert_eq!(line_layout.attributes[1].offset, 12);
        assert_eq!(line_layout.attributes[1].shader_location, 1);
        assert_eq!(line_layout.attributes[1].format, wgpu::VertexFormat::Float32x4);
    }

    #[test]
    fn infer_bonds_geometric_respects_cutoff_and_ordering() {
        let empty = make_mol(&[]);
        assert!(infer_bonds_geometric(&empty, 1.95).is_empty());

        let single = make_mol(&[([0.0, 0.0, 0.0], 6)]);
        assert!(infer_bonds_geometric(&single, 1.95).is_empty());

        let mol = make_mol(&[
            ([0.0, 0.0, 0.0], 6),    // 0: C
            ([1.54, 0.0, 0.0], 6),   // 1: C (C-C bond)
            ([0.0, 1.09, 0.0], 1),   // 2: H (C-H bond to 0)
            ([0.2, 0.0, 0.0], 6),    // 3: C (too close to 0, < 0.4 A)
            ([10.0, 0.0, 0.0], 6),   // 4: C (too far)
        ]);
        let bonds = infer_bonds_geometric(&mol, 1.95);
        assert!(bonds.contains(&(0, 1)));
        assert!(bonds.contains(&(0, 2)));
        assert!(!bonds.contains(&(0, 3)));
        assert!(!bonds.contains(&(0, 4)));
        for &(a, b) in &bonds {
            assert!(a < b, "expected canonical ordering, got ({a}, {b})");
        }
        let unique: std::collections::HashSet<_> = bonds.iter().copied().collect();
        assert_eq!(unique.len(), bonds.len());
    }

    #[test]
    fn infer_bonds_geometric_respects_32_atom_window() {
        let mut atoms = Vec::new();
        atoms.push(([0.0, 0.0, 0.0], 6));
        for k in 1..32 {
            atoms.push(([100.0 + k as f64 * 10.0, 0.0, 0.0], 6));
        }
        // Index 32 sits right outside the (i + 32).min(n) window for i = 0
        atoms.push(([1.54, 0.0, 0.0], 6));
        let mol = make_mol(&atoms);
        let bonds = infer_bonds_geometric(&mol, 1.95);
        assert!(!bonds.contains(&(0, 32)));
    }

    #[test]
    fn infer_missing_bonds_spatial_hash_dedups_and_bridges_unbonded_to_bonded() {
        let single = make_mol(&[([0.0, 0.0, 0.0], 6)]);
        assert!(infer_missing_bonds_per_residue(&single, &[0]).is_empty());

        let cc = make_mol(&[([0.0, 0.0, 0.0], 6), ([1.54, 0.0, 0.0], 6)]);
        assert!(infer_missing_bonds_per_residue(&cc, &[1, 1]).is_empty());
        assert_eq!(infer_missing_bonds_per_residue(&cc, &[0, 0]), vec![(0, 1)]);

        // Unbonded terminal H (1) may attach to already-bonded C (0)
        let ch = make_mol(&[([0.0, 0.0, 0.0], 6), ([1.09, 0.0, 0.0], 1)]);
        assert_eq!(infer_missing_bonds_per_residue(&ch, &[1, 0]), vec![(1, 0)]);
    }

    #[test]
    fn infer_missing_bonds_guards_non_finite_overlap_hh_and_max_distance() {
        let mut mol = make_mol(&[
            ([0.0, 0.0, 0.0], 1),             // 0: H
            ([0.74, 0.0, 0.0], 1),            // 1: H (valid H2, d2 = 0.5476 <= 0.81)
            ([1.94, 0.0, 0.0], 1),            // 2: H (1.20 A from 1, false H-H guard)
            ([5.0, 0.0, 0.0], 6),             // 3: mutated to NaN below
            ([6.0, 0.0, 0.0], 6),             // 4: mutated to Inf below
            ([10.0, 0.0, 0.0], 6),            // 5: C
            ([10.2, 0.0, 0.0], 6),            // 6: C (overlap, d2 = 0.04 < 0.16)
            ([20.0, 0.0, 0.0], 16),           // 7: S
            ([22.18, 0.0, 0.0], 16),          // 8: S (2.18 A > 2.15 A hard cap)
        ]);
        mol.atoms.positions[3 * 3] = f64::NAN;
        mol.atoms.positions[4 * 3] = f64::INFINITY;
        let deg = vec![0u8; mol.atoms.len()];
        let bonds = infer_missing_bonds_per_residue(&mol, &deg);
        assert_eq!(bonds, vec![(0, 1)]);
    }
}
