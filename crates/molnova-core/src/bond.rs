//! Bond — 键数据与来源消歧状态

use crate::atom::AtomId;
use crate::error::{CoreError, Result};

/// 键级
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BondOrder {
    Single,
    Double,
    Triple,
    Aromatic,
    Unknown,
}

/// 键的来源与可信度分类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BondOrigin {
    /// 源记录明确且端点唯一解析
    SourceUnambiguous,
    /// 源记录存在（如 CONECT），但存在歧义
    SourceAmbiguous,
    /// 由几何距离推断（必须显式标明方法 ID，绝不覆盖原始 CONECT）
    Inferred { method_id: u32 },
}

/// 无法唯一绑定 AtomId 的歧义键记录（保留原始 5 字节 serial 标签与候选集合）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousBondRecord {
    pub raw_a: [u8; 5],
    pub raw_b: [u8; 5],
    pub candidates_a: Vec<AtomId>,
    pub candidates_b: Vec<AtomId>,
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
    /// 键来源
    pub origin: Vec<BondOrigin>,
    /// 歧义键记录（不混入已消歧键）
    pub ambiguous: Vec<AmbiguousBondRecord>,
    /// 未解析键统计（例如引用了不存在的 serial）
    pub unresolved_count: usize,
}

impl BondBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            atom_a: Vec::with_capacity(capacity),
            atom_b: Vec::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
            origin: Vec::with_capacity(capacity),
            ambiguous: Vec::new(),
            unresolved_count: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.atom_a.len()
    }

    pub fn is_empty(&self) -> bool {
        self.atom_a.is_empty()
    }

    /// 推入一条已消歧的键（拒绝自环）
    pub fn push(
        &mut self,
        a: AtomId,
        b: AtomId,
        order: BondOrder,
        origin: BondOrigin,
    ) -> Result<()> {
        if a == b {
            return Err(CoreError::Validation(format!(
                "self-loop bond rejected for atom {}",
                a.0
            )));
        }
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.atom_a.push(lo);
        self.atom_b.push(hi);
        self.order.push(order);
        self.origin.push(origin);
        Ok(())
    }

    pub fn validate(&self, atom_count: usize) -> Result<()> {
        let n = self.atom_a.len();
        if self.atom_b.len() != n || self.order.len() != n || self.origin.len() != n {
            return Err(CoreError::Validation(
                "BondBuffer column lengths inconsistent".into(),
            ));
        }
        for i in 0..n {
            let a = self.atom_a[i];
            let b = self.atom_b[i];
            if a.as_usize() >= atom_count {
                return Err(CoreError::InvalidAtomId(a.0));
            }
            if b.as_usize() >= atom_count {
                return Err(CoreError::InvalidAtomId(b.0));
            }
            if a == b {
                return Err(CoreError::Validation(format!(
                    "self-loop bond at index {i} (atom {})",
                    a.0
                )));
            }
        }
        Ok(())
    }
}
