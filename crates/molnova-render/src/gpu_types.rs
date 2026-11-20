//! GpuTypes — GPU 紧凑 POD 数据结构与属性映射
//!
//! 与着色器端顶层顶点/实例数据严格 1:1 二进制对齐（32 字节，4 字节对齐）。

use crate::pipelines::SphereInstance;
use molnova_core::atom::ElementIndex;
use molnova_core::element::{ELEMENTS, UNKNOWN};
use molnova_core::error::{CoreError, Result as CoreResult};
use molnova_core::molecule::Molecule;

/// 紧凑 8 字节 GPU 原子 POD 布局（量化定点坐标与属性打包）
/// - word0: qx (16 bit) | qy (16 bit)
/// - word1: qz (16 bit) | element (8 bit) | flags/style (8 bit)
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuAtomCompact8B {
    pub word0: u32,
    pub word1: u32,
}

impl GpuAtomCompact8B {
    /// 从 16 位量化坐标与元素、标记打包为 8 字节结构体
    pub fn pack(qx: u16, qy: u16, qz: u16, element: u8, flags: u8) -> Self {
        let word0 = (qx as u32) | ((qy as u32) << 16);
        let word1 = (qz as u32) | ((element as u32) << 16) | ((flags as u32) << 24);
        Self { word0, word1 }
    }

    /// 解包为各分量
    pub fn unpack(&self) -> (u16, u16, u16, u8, u8) {
        let qx = (self.word0 & 0xFFFF) as u16;
        let qy = ((self.word0 >> 16) & 0xFFFF) as u16;
        let qz = (self.word1 & 0xFFFF) as u16;
        let element = ((self.word1 >> 16) & 0xFF) as u8;
        let flags = ((self.word1 >> 24) & 0xFF) as u8;
        (qx, qy, qz, element, flags)
    }
}

/// GPU 端紧凑原子 POD 数据结构（32 字节，对齐 4 字节）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuAtom {
    /// 空间坐标 [x, y, z]（单位：埃）
    pub position: [f32; 3],
    /// 渲染半径（单位：埃）
    pub radius: f32,
    /// 颜色及不透明度 [r, g, b, a]
    pub color: [f32; 4],
}

impl GpuAtom {
    /// 获取原子序数对应的 CPK 颜色 [r, g, b, a]
    pub fn element_color(element_atomic_number: u8) -> [f32; 4] {
        let z = element_atomic_number as usize;
        let elem = if z < ELEMENTS.len() {
            &ELEMENTS[z]
        } else {
            &UNKNOWN
        };
        [elem.color[0], elem.color[1], elem.color[2], 1.0]
    }

    /// 获取原子序数对应的共价半径（单位：埃）
    pub fn element_covalent_radius(element_atomic_number: u8) -> f32 {
        let z = element_atomic_number as usize;
        let elem = if z < ELEMENTS.len() {
            &ELEMENTS[z]
        } else {
            &UNKNOWN
        };
        elem.covalent_radius
    }

    /// 直接由组件构造
    pub const fn new(position: [f32; 3], radius: f32, color: [f32; 4]) -> Self {
        Self {
            position,
            radius,
            color,
        }
    }

    /// 从原始坐标 [x, y, z] (f64) 与元素类型构造
    pub fn from_atom(pos: [f64; 3], element: impl Into<ElementIndex>) -> Self {
        Self::from_atom_scaled(pos, element, 1.0)
    }

    /// 从原始坐标与元素类型构造，并应用自定义半径缩放系数
    pub fn from_atom_scaled(
        pos: [f64; 3],
        element: impl Into<ElementIndex>,
        radius_scale: f32,
    ) -> Self {
        let elem_idx = element.into();
        let z = elem_idx.0 as usize;
        let elem = if z < ELEMENTS.len() {
            &ELEMENTS[z]
        } else {
            &UNKNOWN
        };
        let radius = elem.vdw_radius * radius_scale;
        let color = [elem.color[0], elem.color[1], elem.color[2], 1.0];
        Self {
            position: [pos[0] as f32, pos[1] as f32, pos[2] as f32],
            radius,
            color,
        }
    }

    /// 从 Molecule 的第 idx 个原子提取并转换
    pub fn from_molecule_atom(mol: &Molecule, index: usize) -> CoreResult<Self> {
        Self::from_molecule_atom_scaled(mol, index, 1.0)
    }

    /// 从 Molecule 的第 idx 个原子提取并转换（指定半径缩放）
    pub fn from_molecule_atom_scaled(
        mol: &Molecule,
        index: usize,
        radius_scale: f32,
    ) -> CoreResult<Self> {
        if index >= mol.atoms.len() {
            return Err(CoreError::IndexOutOfBounds(index as u64));
        }
        let pos = [
            mol.atoms.positions[index * 3],
            mol.atoms.positions[index * 3 + 1],
            mol.atoms.positions[index * 3 + 2],
        ];
        let elem = mol.atoms.elements[index];
        Ok(Self::from_atom_scaled(pos, elem, radius_scale))
    }
}

impl From<GpuAtom> for SphereInstance {
    fn from(atom: GpuAtom) -> Self {
        SphereInstance {
            center: atom.position,
            radius: atom.radius,
            color: atom.color,
        }
    }
}

impl From<SphereInstance> for GpuAtom {
    fn from(inst: SphereInstance) -> Self {
        GpuAtom {
            position: inst.center,
            radius: inst.radius,
            color: inst.color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gpu_atom_memory_layout_and_stride() {
        assert_eq!(std::mem::size_of::<GpuAtom>(), 32);
        assert_eq!(std::mem::align_of::<GpuAtom>(), 4);

        // 验证结构体内部字段偏移量与 WGSL VertexInput location 0, 1, 2 一致
        let dummy = GpuAtom::new([1.0, 2.0, 3.0], 1.5, [0.1, 0.2, 0.3, 1.0]);
        let base_ptr = &dummy as *const _ as usize;
        let pos_ptr = &dummy.position as *const _ as usize;
        let rad_ptr = &dummy.radius as *const _ as usize;
        let col_ptr = &dummy.color as *const _ as usize;

        assert_eq!(pos_ptr - base_ptr, 0);
        assert_eq!(rad_ptr - base_ptr, 12);
        assert_eq!(col_ptr - base_ptr, 16);
    }

    #[test]
    fn test_gpu_atom_from_element_mapping() {
        // 碳元素 (Z=6): 灰色，范德华半径 1.70 Å
        let c_atom = GpuAtom::from_atom([10.0, 20.0, 30.0], 6u8);
        assert_eq!(c_atom.position, [10.0, 20.0, 30.0]);
        assert!((c_atom.radius - 1.70).abs() < 1e-4);
        assert!((c_atom.color[0] - 0.56).abs() < 1e-2);

        // 氧元素 (Z=8): 红色，范德华半径 1.52 Å
        let o_atom = GpuAtom::from_atom([0.0, 0.0, 0.0], ElementIndex(8));
        assert!((o_atom.radius - 1.52).abs() < 1e-4);
        assert!((o_atom.color[0] - 1.00).abs() < 1e-2);

        // 未知/越界元素 fallback 到 UNKNOWN (粉色，1.50 Å)
        let unk = GpuAtom::from_atom([1.0, 1.0, 1.0], 250u8);
        assert!((unk.radius - 1.50).abs() < 1e-4);
        assert!((unk.color[0] - 1.00).abs() < 1e-2);
        assert!((unk.color[1] - 0.20).abs() < 1e-2);
    }
}
