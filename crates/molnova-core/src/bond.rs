//! Bond — 键数据

use crate::atom::AtomId;

/// 键类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BondOrder {
    Single,
    Double,
    Triple,
    Aromatic,
    Unknown,
}

/// 键（SOA 布局）
#[derive(Debug, Clone, Default)]
pub struct BondBuffer {
    /// 左原子 ID
    pub atom_a: Vec<AtomId>,
    /// 右原子 ID
    pub atom_b: Vec<AtomId>,
    /// 键级
    pub order: Vec<BondOrder>,
}

impl BondBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            atom_a: Vec::with_capacity(capacity),
            atom_b: Vec::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
        }
    }

    pub fn len(&self) -> usize {
        self.atom_a.len()
    }

    pub fn is_empty(&self) -> bool {
        self.atom_a.is_empty()
    }
}
