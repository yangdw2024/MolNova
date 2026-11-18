//! Molecule — 完整分子结构

use crate::atom::AtomBuffer;
use crate::bond::BondBuffer;

/// 晶胞（纳米）
#[derive(Debug, Clone, Copy, Default)]
pub struct UnitCell {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub alpha: f64,
    pub beta: f64,
    pub gamma: f64,
}

/// 分子（SOA 数据 + 拓扑）
#[derive(Debug, Clone, Default)]
pub struct Molecule {
    /// 原子缓冲区
    pub atoms: AtomBuffer,
    /// 键缓冲区
    pub bonds: BondBuffer,
    /// 晶胞
    pub cell: Option<UnitCell>,
    /// 分子名
    pub name: String,
    /// 来源文件
    pub source: Option<String>,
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
}
