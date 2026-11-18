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

    /// 从 Molecule 构建 GPU 键缓冲区
    ///
    /// 若无权威键且 `allow_infer == true`，可显式基于真实共价半径几何推断，决不依赖重复 serial 生成错误键
    pub fn from_molecule(
        device: &wgpu::Device,
        mol: &Molecule,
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

        let mut instances: Vec<BondInstance> = Vec::new();
        let mut line_vertices: Vec<LineVertex> = Vec::new();

        if !mol.bonds.is_empty() {
            // 采用权威消歧键
            for i in 0..mol.bonds.len() {
                let a_idx = mol.bonds.atom_a[i].as_usize();
                let b_idx = mol.bonds.atom_b[i].as_usize();
                if a_idx >= n_atoms || b_idx >= n_atoms {
                    continue;
                }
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
                let col_a = GpuAtom::element_color(mol.atoms.elements[a_idx].0);
                let col_b = GpuAtom::element_color(mol.atoms.elements[b_idx].0);

                let flags = match mol.bonds.origin.get(i) {
                    Some(molnova_core::bond::BondOrigin::SourceAmbiguous) => {
                        has_ambiguous = true;
                        2
                    }
                    Some(molnova_core::bond::BondOrigin::Inferred { .. }) => 1,
                    _ => 0,
                };

                instances.push(BondInstance {
                    p0: pa,
                    radius: bond_radius,
                    p1: pb,
                    flags,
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
        } else if allow_infer && n_atoms <= 100_000 {
            // 显式几何推断（仅用于无键格式如 GRO，或显式请求几何连接）
            is_inferred = true;
            let pairs = infer_bonds_geometric(mol, 1.95);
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
                let col_a = GpuAtom::element_color(mol.atoms.elements[a_idx].0);
                let col_b = GpuAtom::element_color(mol.atoms.elements[b_idx].0);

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
