//! Bond — 键数据与来源消歧状态

use crate::atom::AtomId;
use crate::error::{CoreError, Result};
use crate::sha256::Sha256;
use crate::storage::source::count_duplicate_labels;
use std::collections::{BTreeSet, HashMap};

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

/// CONECT 解析与消歧统计（严格区分 raw label pair 与已消歧 AtomId bond）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConectStats {
    pub conect_records: usize,
    pub directed_raw_pairs: usize,
    pub unique_raw_pairs: usize,
    pub duplicate_source_labels: usize,
    pub unique_raw_pairs_with_ambiguous_labels: usize,
    pub resolved_bonds: usize,
    pub ambiguous_bonds: usize,
    pub unresolved_bonds: usize,
    pub bond_raw_labels_ascii_padded_sha256: String,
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
    /// 来源 CONECT 消歧统计
    pub conect_stats: ConectStats,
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
            conect_stats: ConectStats::default(),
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

fn pad5(s: &str) -> [u8; 5] {
    let mut out = [b' '; 5];
    let bytes = s.as_bytes();
    let take = bytes.len().min(5);
    out[..take].copy_from_slice(&bytes[..take]);
    out
}

/// 解析与消歧 CONECT 原始端点对：
/// - 双向/重复/自环去重
/// - 仅当两端 serial 标签均唯一映射到单个 AtomId 时才写入 `BondOrigin::SourceUnambiguous`
/// - 涉及重复 serial 标签的对进入 `ambiguous`，绝不猜测或错误绑定
pub fn resolve_connections(
    conect_records: usize,
    raw_pairs: &[(String, String)],
    multimap: &HashMap<String, Vec<AtomId>>,
    bonds: &mut BondBuffer,
) -> ConectStats {
    let mut edges: BTreeSet<(String, String)> = BTreeSet::new();
    for (a, b) in raw_pairs {
        if a == b || a.is_empty() || b.is_empty() {
            continue;
        }
        if a <= b {
            edges.insert((a.clone(), b.clone()));
        } else {
            edges.insert((b.clone(), a.clone()));
        }
    }

    let mut hasher = Sha256::new();
    let mut resolved_bonds = 0usize;
    let mut ambiguous_bonds = 0usize;
    let mut unresolved_bonds = 0usize;
    let mut unique_ambiguous_pairs = 0usize;

    for (la, lb) in &edges {
        let pa = pad5(la);
        let pb = pad5(lb);
        hasher.update(&pa);
        hasher.update(&pb);

        let cand_a = multimap.get(la);
        let cand_b = multimap.get(lb);
        match (cand_a, cand_b) {
            (Some(va), Some(vb)) => {
                if va.len() > 1 || vb.len() > 1 {
                    unique_ambiguous_pairs += 1;
                    ambiguous_bonds += 1;
                    bonds.ambiguous.push(AmbiguousBondRecord {
                        raw_a: pa,
                        raw_b: pb,
                        candidates_a: va.clone(),
                        candidates_b: vb.clone(),
                    });
                } else if va.len() == 1 && vb.len() == 1 {
                    let id_a = va[0];
                    let id_b = vb[0];
                    if id_a != id_b
                        && bonds
                            .push(id_a, id_b, BondOrder::Single, BondOrigin::SourceUnambiguous)
                            .is_ok()
                    {
                        resolved_bonds += 1;
                    }
                } else {
                    unresolved_bonds += 1;
                }
            }
            _ => {
                unresolved_bonds += 1;
            }
        }
    }

    bonds.unresolved_count += unresolved_bonds;
    let stats = ConectStats {
        conect_records,
        directed_raw_pairs: raw_pairs.len(),
        unique_raw_pairs: edges.len(),
        duplicate_source_labels: count_duplicate_labels(multimap),
        unique_raw_pairs_with_ambiguous_labels: unique_ambiguous_pairs,
        resolved_bonds,
        ambiguous_bonds,
        unresolved_bonds,
        bond_raw_labels_ascii_padded_sha256: hasher.finalize_hex(),
    };
    bonds.conect_stats = stats.clone();
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bond_buffer_push_canonicalizes_endpoints_and_rejects_self_loops() {
        let mut buf = BondBuffer::new(4);
        assert!(buf.is_empty());
        assert_eq!(buf.len(), 0);

        buf.push(
            AtomId(5),
            AtomId(2),
            BondOrder::Double,
            BondOrigin::Inferred { method_id: 7 },
        )
        .expect("distinct endpoints must succeed");

        assert_eq!(buf.len(), 1);
        assert!(!buf.is_empty());
        assert_eq!(buf.atom_a[0], AtomId(2));
        assert_eq!(buf.atom_b[0], AtomId(5));
        assert_eq!(buf.order[0], BondOrder::Double);
        assert_eq!(buf.origin[0], BondOrigin::Inferred { method_id: 7 });

        let err = buf
            .push(AtomId(3), AtomId(3), BondOrder::Single, BondOrigin::SourceUnambiguous)
            .expect_err("self-loop must be rejected");
        assert!(matches!(err, CoreError::Validation(_)));
        assert_eq!(buf.len(), 1);
    }

    #[test]
    fn bond_buffer_validate_checks_lengths_bounds_and_self_loops() {
        let mut buf = BondBuffer::new(2);
        buf.push(AtomId(0), AtomId(2), BondOrder::Single, BondOrigin::SourceUnambiguous)
            .unwrap();
        assert!(buf.validate(3).is_ok());
        assert!(matches!(buf.validate(2), Err(CoreError::InvalidAtomId(2))));

        buf.order.pop();
        assert!(matches!(buf.validate(3), Err(CoreError::Validation(_))));
        buf.order.push(BondOrder::Single);

        buf.atom_a.push(AtomId(1));
        buf.atom_b.push(AtomId(1));
        buf.order.push(BondOrder::Aromatic);
        buf.origin.push(BondOrigin::SourceAmbiguous);
        assert!(matches!(buf.validate(3), Err(CoreError::Validation(_))));
    }

    #[test]
    fn resolve_connections_dedups_disambiguates_and_hashes_deterministically() {
        let mut multimap = HashMap::new();
        multimap.insert("1".to_string(), vec![AtomId(0)]);
        multimap.insert("2".to_string(), vec![AtomId(1)]);
        multimap.insert("10".to_string(), vec![AtomId(2), AtomId(3)]);
        multimap.insert("20".to_string(), vec![]);

        let raw_a = vec![
            ("2".to_string(), "1".to_string()),
            ("1".to_string(), "2".to_string()),
            ("1".to_string(), "1".to_string()),
            ("".to_string(), "2".to_string()),
            ("10".to_string(), "1".to_string()),
            ("20".to_string(), "1".to_string()),
            ("99".to_string(), "1".to_string()),
        ];
        let raw_b = vec![
            ("99".to_string(), "1".to_string()),
            ("1".to_string(), "20".to_string()),
            ("1".to_string(), "10".to_string()),
            ("1".to_string(), "2".to_string()),
        ];

        let mut buf_a = BondBuffer::default();
        let stats_a = resolve_connections(4, &raw_a, &multimap, &mut buf_a);

        let mut buf_b = BondBuffer::default();
        let stats_b = resolve_connections(4, &raw_b, &multimap, &mut buf_b);

        assert_eq!(stats_a.conect_records, 4);
        assert_eq!(stats_a.directed_raw_pairs, 7);
        assert_eq!(stats_a.unique_raw_pairs, 4);
        assert_eq!(stats_a.duplicate_source_labels, 1);
        assert_eq!(stats_a.unique_raw_pairs_with_ambiguous_labels, 1);
        assert_eq!(stats_a.resolved_bonds, 1);
        assert_eq!(stats_a.ambiguous_bonds, 1);
        assert_eq!(stats_a.unresolved_bonds, 2);
        assert_eq!(buf_a.unresolved_count, 2);

        assert_eq!(buf_a.len(), 1);
        assert_eq!(buf_a.atom_a[0], AtomId(0));
        assert_eq!(buf_a.atom_b[0], AtomId(1));
        assert_eq!(buf_a.origin[0], BondOrigin::SourceUnambiguous);

        assert_eq!(buf_a.ambiguous.len(), 1);
        assert_eq!(buf_a.ambiguous[0].raw_a, *b"1    ");
        assert_eq!(buf_a.ambiguous[0].raw_b, *b"10   ");
        assert_eq!(buf_a.ambiguous[0].candidates_a, vec![AtomId(0)]);
        assert_eq!(buf_a.ambiguous[0].candidates_b, vec![AtomId(2), AtomId(3)]);

        assert_eq!(
            stats_a.bond_raw_labels_ascii_padded_sha256,
            stats_b.bond_raw_labels_ascii_padded_sha256
        );
        assert_eq!(stats_a.bond_raw_labels_ascii_padded_sha256.len(), 64);
    }
}
