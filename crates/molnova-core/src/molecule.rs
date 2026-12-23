//! Molecule — 完整分子结构

use crate::atom::AtomBuffer;
use crate::bond::BondBuffer;
use crate::error::Result;
use crate::residue::{
    AtomNameDictionary, ChainDictionary, ResidueDictionary, UnknownElementDiagnostics,
};
use crate::sha256::Sha256;

/// 晶胞（支持正交与三斜晶胞，内部长度统一 Å）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UnitCell {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub alpha: f64,
    pub beta: f64,
    pub gamma: f64,
    /// 3x3 晶胞矩阵（列向量 v1, v2, v3，单位 Å）
    pub matrix_angstrom: [[f64; 3]; 3],
}

impl UnitCell {
    /// 从 PDB CRYST1 参数 (Å, 度) 构造晶胞
    pub fn from_pdb_cryst1(
        a: f64,
        b: f64,
        c: f64,
        alpha: f64,
        beta: f64,
        gamma: f64,
    ) -> Option<Self> {
        if ![a, b, c, alpha, beta, gamma].iter().all(|v| v.is_finite())
            || a <= 0.0
            || b <= 0.0
            || c <= 0.0
        {
            return None;
        }
        let ar = alpha.to_radians();
        let br = beta.to_radians();
        let gr = gamma.to_radians();
        let cos_a = ar.cos();
        let cos_b = br.cos();
        let cos_g = gr.cos();
        let sin_g = gr.sin();
        if sin_g.abs() < 1e-12 {
            return None;
        }
        let v1 = [a, 0.0, 0.0];
        let v2 = [b * cos_g, b * sin_g, 0.0];
        let cx = c * cos_b;
        let cy = c * (cos_a - cos_b * cos_g) / sin_g;
        let cz_sq = c * c - cx * cx - cy * cy;
        if cz_sq <= 0.0 {
            return None;
        }
        let v3 = [cx, cy, cz_sq.sqrt()];
        let cell = Self {
            a,
            b,
            c,
            alpha,
            beta,
            gamma,
            matrix_angstrom: [v1, v2, v3],
        };
        if !cell.is_non_singular() {
            return None;
        }
        Some(cell)
    }
    /// 从 GRO 盒参数构造晶胞（from_gro_box 契约函数）
    pub fn from_gro_box(values_nm: &[f64]) -> Option<Self> {
        Self::from_gro_box_nm(values_nm)
    }

    /// 从 GRO 3 分量或 9 分量盒向量（nm）构造（自动转换至 Å）
    pub fn from_gro_box_nm(values_nm: &[f64]) -> Option<Self> {
        // 先检查所有输入值必须为有限数
        if !values_nm.iter().all(|v| v.is_finite()) {
            return None;
        }
        let m = match values_nm.len() {
            3 => [
                [values_nm[0] * 10.0, 0.0, 0.0],
                [0.0, values_nm[1] * 10.0, 0.0],
                [0.0, 0.0, values_nm[2] * 10.0],
            ],
            // GRO 9 分量顺序: v1(x) v2(y) v3(z) v1(y) v1(z) v2(x) v2(z) v3(x) v3(y)
            9 => [
                [
                    values_nm[0] * 10.0,
                    values_nm[3] * 10.0,
                    values_nm[4] * 10.0,
                ],
                [
                    values_nm[5] * 10.0,
                    values_nm[1] * 10.0,
                    values_nm[6] * 10.0,
                ],
                [
                    values_nm[7] * 10.0,
                    values_nm[8] * 10.0,
                    values_nm[2] * 10.0,
                ],
            ],
            _ => return None,
        };
        let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        let a = norm(m[0]);
        let b = norm(m[1]);
        let c = norm(m[2]);
        if a <= 0.0 || b <= 0.0 || c <= 0.0 {
            return None;
        }
        let alpha = (dot(m[1], m[2]) / (b * c))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let beta = (dot(m[0], m[2]) / (a * c))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let gamma = (dot(m[0], m[1]) / (a * b))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let cell = Self {
            a,
            b,
            c,
            alpha,
            beta,
            gamma,
            matrix_angstrom: m,
        };
        if !cell.is_non_singular() {
            return None;
        }
        Some(cell)
    }

    /// 3×3 晶胞矩阵行列式（单位 Å³；有向体积）
    pub fn determinant(&self) -> f64 {
        let m = self.matrix_angstrom;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[1][0] * (m[0][1] * m[2][2] - m[0][2] * m[2][1])
            + m[2][0] * (m[0][1] * m[1][2] - m[0][2] * m[1][1])
    }

    /// 奇异性护栏：`|det(lattice)| > 1e-8` 且有限，避免零体积/共面晶胞导致除零与 NaN
    pub fn is_non_singular(&self) -> bool {
        let det = self.determinant();
        det.is_finite() && det.abs() > 1e-8
    }
}

/// 分子（SOA 数据 + 字典 + 拓扑）
#[derive(Debug, Clone, Default)]
pub struct Molecule {
    /// 原子缓冲区
    pub atoms: AtomBuffer,
    /// 键缓冲区
    pub bonds: BondBuffer,
    /// 原子名、残基、链字典
    pub atom_names: AtomNameDictionary,
    pub residues: ResidueDictionary,
    pub chains: ChainDictionary,
    /// 未识别元素诊断
    pub unknown_elements: UnknownElementDiagnostics,
    /// 来源 5 字节原始 serial 标签（与 AtomId 0..N-1 一一对应）
    pub source_serials: Vec<[u8; 5]>,
    /// 晶胞
    pub cell: Option<UnitCell>,
    /// 分子名
    pub name: String,
    /// 来源文件
    pub source: Option<String>,
    /// 源文件 SHA-256
    pub source_sha256: Option<String>,
}

impl Molecule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn atom_count(&self) -> u64 {
        self.atoms.len() as u64
    }

    pub fn bond_count(&self) -> u64 {
        self.bonds.len() as u64
    }

    pub fn validate(&self) -> Result<()> {
        self.atoms.validate()?;
        self.bonds.validate(self.atoms.len())?;
        Ok(())
    }

    /// 计算分子 XYZ 包围盒 (min_A, max_A)
    pub fn bounding_box(&self) -> Option<([f64; 3], [f64; 3])> {
        if self.atoms.is_empty() {
            return None;
        }
        let mut min_p = [f64::INFINITY; 3];
        let mut max_p = [f64::NEG_INFINITY; 3];
        for chunk in self.atoms.positions.as_chunks::<3>().0 {
            for k in 0..3 {
                if chunk[k] < min_p[k] {
                    min_p[k] = chunk[k];
                }
                if chunk[k] > max_p[k] {
                    max_p[k] = chunk[k];
                }
            }
        }
        Some((min_p, max_p))
    }

    /// 计算与独立 golden_oracle.py 一致的规范毫埃 (milli-Å, i64 LE) SHA-256 校验值
    pub fn xyz_milli_a_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        for chunk in self.atoms.positions.as_chunks::<3>().0 {
            for &coord in chunk {
                let q = (coord * 1000.0).round() as i64;
                hasher.update(&q.to_le_bytes());
            }
        }
        hasher.finalize_hex()
    }
}
