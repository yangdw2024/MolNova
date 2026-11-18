//! Residue, AtomName, Chain 字典与未识别元素诊断

use std::collections::HashMap;

/// 原子名称字符串驻留字典（索引 0 保留为 "" 空名，有效名称从 0 起或按首次 intern 稳定分配）
#[derive(Debug, Clone)]
pub struct AtomNameDictionary {
    names: Vec<String>,
    lookup: HashMap<String, u32>,
}

impl Default for AtomNameDictionary {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomNameDictionary {
    pub fn new() -> Self {
        let mut dict = Self {
            names: Vec::new(),
            lookup: HashMap::new(),
        };
        // 索引 0 保留为空/未指定原子名，避免有效原子名与默认 0 混淆
        dict.intern("");
        dict
    }

    /// 驻留原子名称并返回稳定 `u32` 索引
    pub fn intern(&mut self, name: &str) -> u32 {
        let trimmed = name.trim();
        if let Some(&idx) = self.lookup.get(trimmed) {
            return idx;
        }
        let idx = u32::try_from(self.names.len()).expect("atom name dictionary overflow");
        let owned = trimmed.to_string();
        self.names.push(owned.clone());
        self.lookup.insert(owned, idx);
        idx
    }

    pub fn get(&self, idx: u32) -> Option<&str> {
        self.names.get(idx as usize).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// 残基标识键：(链索引, 残基序号, 插入码, 残基名)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResidueKey {
    pub chain_idx: i8,
    pub res_seq: i32,
    pub icode: char,
    pub res_name: String,
}

/// 残基元数据字典
#[derive(Debug, Clone, Default)]
pub struct ResidueDictionary {
    residues: Vec<ResidueKey>,
    lookup: HashMap<ResidueKey, i32>,
}

impl ResidueDictionary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, chain_idx: i8, res_seq: i32, icode: char, res_name: &str) -> i32 {
        let key = ResidueKey {
            chain_idx,
            res_seq,
            icode,
            res_name: res_name.trim().to_string(),
        };
        if let Some(&idx) = self.lookup.get(&key) {
            return idx;
        }
        let idx = i32::try_from(self.residues.len()).expect("residue dictionary overflow");
        self.residues.push(key.clone());
        self.lookup.insert(key, idx);
        idx
    }

    pub fn get(&self, idx: i32) -> Option<&ResidueKey> {
        if idx < 0 {
            return None;
        }
        self.residues.get(idx as usize)
    }

    pub fn len(&self) -> usize {
        self.residues.len()
    }

    pub fn is_empty(&self) -> bool {
        self.residues.is_empty()
    }
}

/// 链标识符字典（最多支持 127 个独立链索引 `0..=126`，超界映射至 `-1` 未知/溢出桶并记录）
#[derive(Debug, Clone)]
pub struct ChainDictionary {
    chains: Vec<String>,
    lookup: HashMap<String, i8>,
    pub overflow_count: usize,
}

impl Default for ChainDictionary {
    fn default() -> Self {
        Self::new()
    }
}

impl ChainDictionary {
    pub fn new() -> Self {
        let mut dict = Self {
            chains: Vec::new(),
            lookup: HashMap::new(),
            overflow_count: 0,
        };
        dict.intern("");
        dict
    }

    pub fn intern(&mut self, chain: &str) -> i8 {
        let trimmed = chain.trim();
        if let Some(&idx) = self.lookup.get(trimmed) {
            return idx;
        }
        if self.chains.len() >= i8::MAX as usize {
            self.overflow_count += 1;
            return -1;
        }
        let idx = self.chains.len() as i8;
        let owned = trimmed.to_string();
        self.chains.push(owned.clone());
        self.lookup.insert(owned, idx);
        idx
    }

    pub fn get(&self, idx: i8) -> Option<&str> {
        if idx < 0 {
            return None;
        }
        self.chains.get(idx as usize).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.chains.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chains.is_empty()
    }
}

/// 未识别元素诊断统计
#[derive(Debug, Clone, Default)]
pub struct UnknownElementDiagnostics {
    pub total_unknown: usize,
    pub symbol_counts: HashMap<String, usize>,
}

impl UnknownElementDiagnostics {
    pub fn record(&mut self, raw_symbol: &str) {
        self.total_unknown += 1;
        *self
            .symbol_counts
            .entry(raw_symbol.trim().to_string())
            .or_insert(0) += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_f1_02_dictionaries_and_unknown_diagnostics() {
        let mut names = AtomNameDictionary::new();
        let c1 = names.intern("C1");
        let c1_dup = names.intern(" C1 ");
        let cl = names.intern("Cl");
        assert_ne!(c1, 0);
        assert_eq!(c1, c1_dup);
        assert_ne!(c1, cl);
        assert_eq!(names.get(c1), Some("C1"));
        assert_eq!(names.get(u32::MAX), None);

        let mut chains = ChainDictionary::new();
        let ch_a = chains.intern("A");
        let ch_a2 = chains.intern("A");
        let ch_b = chains.intern("B");
        assert_eq!(ch_a, ch_a2);
        assert_ne!(ch_a, ch_b);
        assert_eq!(chains.get(ch_a), Some("A"));
        assert_eq!(chains.get(-1), None);

        let mut residues = ResidueDictionary::new();
        let r1 = residues.intern(ch_a, 1, ' ', "DON");
        let r1_dup = residues.intern(ch_a, 1, ' ', "DON");
        let r2 = residues.intern(ch_a, 1, 'A', "DON");
        assert_eq!(r1, r1_dup);
        assert_ne!(r1, r2);
        assert_eq!(residues.get(r2).unwrap().icode, 'A');

        let mut diag = UnknownElementDiagnostics::default();
        diag.record("X1");
        diag.record("X1");
        assert_eq!(diag.total_unknown, 2);
        assert_eq!(diag.symbol_counts.get("X1"), Some(&2));
    }
}
