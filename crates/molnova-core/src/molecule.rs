//! Molecule — 完整分子结构

use crate::atom::AtomBuffer;
use crate::bond::BondBuffer;
use crate::error::Result;
use crate::residue::{
    AtomNameDictionary, ChainDictionary, ResidueDictionary, UnknownElementDiagnostics,
};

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
    /// 从 GRO 3 分量或 9 分量盒向量（nm）构造（自动转换至 Å）
    pub fn from_gro_box_nm(values_nm: &[f64]) -> Option<Self> {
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
        Some(Self {
            a,
            b,
            c,
            alpha,
            beta,
            gamma,
            matrix_angstrom: m,
        })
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
}
