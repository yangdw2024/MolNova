//! Atom — SOA 布局的原子数据与稳定 AtomId

use crate::error::{CoreError, Result};

/// 全局原子 ID（连续编号 0..N-1，独立于来源文件 serial）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AtomId(pub u32);

/// 32 位 Tile 标识符（支持超过 65,536 个 tile，绝不做脆弱的 `(tile_id << 16)` 位拼接）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileId(pub u32);

/// 原子在可变长 Tile 中的逻辑定位（`AtomId = tile.first_atom_id + local_index`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AtomLocation {
    pub tile_id: TileId,
    pub local_index: u32,
}

impl AtomId {
    /// 由 0-based 索引安全构造 `AtomId`，溢出 `u32::MAX` 返回 `Err`
    pub fn from_index(idx: usize) -> Result<Self> {
        let id = u32::try_from(idx).map_err(|_| CoreError::IndexOutOfBounds(idx as u64))?;
        Ok(Self(id))
    }

    /// 按 P4-03 契约 `AtomId = tile.first_atom_id + local_index` 安全构造（带溢出检查）
    pub fn from_tile_local(first_atom_id: u64, local_index: u32) -> Result<Self> {
        let global = first_atom_id
            .checked_add(local_index as u64)
            .ok_or(CoreError::IndexOutOfBounds(u64::MAX))?;
        let id = u32::try_from(global).map_err(|_| CoreError::IndexOutOfBounds(global))?;
        Ok(Self(id))
    }

    pub fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// 元素类型索引（对应元素周期表原子序数 1-118，0 为 UNKNOWN）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ElementIndex(pub u8);

impl From<u8> for ElementIndex {
    fn from(val: u8) -> Self {
        Self(val)
    }
}

/// 原子位置（埃，f64 用于精确计算）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionAngstrom(pub [f64; 3]);

/// 单个原子的只读详情视图
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtomDetail {
    pub id: AtomId,
    pub position: PositionAngstrom,
    pub element: ElementIndex,
    pub name_index: u32,
    pub residue_index: i32,
    pub chain_index: i8,
    pub selected: bool,
    pub hidden: bool,
}

/// SOA 布局的原子缓冲区（ROI / 精确工作集）
#[derive(Debug, Clone, Default)]
pub struct AtomBuffer {
    /// 坐标数组（每原子 3 个 f64，单位 Å）
    pub positions: Vec<f64>,
    /// 元素类型数组
    pub elements: Vec<ElementIndex>,
    /// 原子名（字典压缩的索引）
    pub name_indices: Vec<u32>,
    /// 残基索引
    pub residue_indices: Vec<i32>,
    /// 链索引
    pub chain_indices: Vec<i8>,
    /// 选中状态（bit-packed，len == ceil(N/64)）
    pub selected: Vec<u64>,
    /// 隐藏状态（bit-packed，len == ceil(N/64)）
    pub hidden: Vec<u64>,
}

impl AtomBuffer {
    /// 创建指定容量的空缓冲区
    pub fn new(capacity: usize) -> Self {
        let words = capacity.div_ceil(64);
        Self {
            positions: Vec::with_capacity(capacity * 3),
            elements: Vec::with_capacity(capacity),
            name_indices: Vec::with_capacity(capacity),
            residue_indices: Vec::with_capacity(capacity),
            chain_indices: Vec::with_capacity(capacity),
            selected: Vec::with_capacity(words),
            hidden: Vec::with_capacity(words),
        }
    }

    /// 原子数量
    pub fn len(&self) -> usize {
        self.elements.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// 原子字段同步 push；任何校验失败绝不产生列长度不一致
    pub fn push(
        &mut self,
        pos: PositionAngstrom,
        element: ElementIndex,
        name_index: u32,
        residue_index: i32,
        chain_index: i8,
    ) -> Result<AtomId> {
        if !pos.0.iter().all(|v| v.is_finite()) {
            return Err(CoreError::Validation(format!(
                "non-finite atom coordinate: {:?}",
                pos.0
            )));
        }
        let next_idx = self.elements.len();
        let id = AtomId::from_index(next_idx)?;

        self.positions.extend_from_slice(&pos.0);
        self.elements.push(element);
        self.name_indices.push(name_index);
        self.residue_indices.push(residue_index);
        self.chain_indices.push(chain_index);

        let needed_words = (next_idx + 1).div_ceil(64);
        if self.selected.len() < needed_words {
            self.selected.resize(needed_words, 0);
        }
        if self.hidden.len() < needed_words {
            self.hidden.resize(needed_words, 0);
        }

        Ok(id)
    }

    /// 校验全部 SOA 列长度一致性、bitset 长度与坐标有限性
    pub fn validate(&self) -> Result<()> {
        let n = self.elements.len();
        if u32::try_from(n).is_err() {
            return Err(CoreError::Validation(format!(
                "atom count {n} exceeds u32::MAX"
            )));
        }
        if self.positions.len() != n * 3 {
            return Err(CoreError::Validation(format!(
                "positions length {} != {} * 3",
                self.positions.len(),
                n
            )));
        }
        if self.name_indices.len() != n {
            return Err(CoreError::Validation(format!(
                "name_indices length {} != {n}",
                self.name_indices.len()
            )));
        }
        if self.residue_indices.len() != n {
            return Err(CoreError::Validation(format!(
                "residue_indices length {} != {n}",
                self.residue_indices.len()
            )));
        }
        if self.chain_indices.len() != n {
            return Err(CoreError::Validation(format!(
                "chain_indices length {} != {n}",
                self.chain_indices.len()
            )));
        }
        let expected_words = n.div_ceil(64);
        if self.selected.len() != expected_words {
            return Err(CoreError::Validation(format!(
                "selected bitset words {} != expected {expected_words}",
                self.selected.len()
            )));
        }
        if self.hidden.len() != expected_words {
            return Err(CoreError::Validation(format!(
                "hidden bitset words {} != expected {expected_words}",
                self.hidden.len()
            )));
        }
        for (i, v) in self.positions.iter().enumerate() {
            if !v.is_finite() {
                return Err(CoreError::Validation(format!(
                    "non-finite coordinate at positions[{i}]: {v}"
                )));
            }
        }
        Ok(())
    }

    /// 安全读取指定 `AtomId` 的完整属性
    pub fn get(&self, id: AtomId) -> Result<AtomDetail> {
        let idx = id.as_usize();
        if idx >= self.elements.len() || self.positions.len() < (idx + 1) * 3 {
            return Err(CoreError::InvalidAtomId(id.0));
        }
        let p = idx * 3;
        Ok(AtomDetail {
            id,
            position: PositionAngstrom([
                self.positions[p],
                self.positions[p + 1],
                self.positions[p + 2],
            ]),
            element: self.elements[idx],
            name_index: self.name_indices[idx],
            residue_index: self.residue_indices[idx],
            chain_index: self.chain_indices[idx],
            selected: self.is_selected(id)?,
            hidden: self.is_hidden(id)?,
        })
    }

    pub fn is_selected(&self, id: AtomId) -> Result<bool> {
        let idx = id.as_usize();
        if idx >= self.elements.len() {
            return Err(CoreError::InvalidAtomId(id.0));
        }
        let word = idx / 64;
        let bit = idx % 64;
        Ok(self.selected.get(word).is_some_and(|w| (w >> bit) & 1 == 1))
    }

    pub fn set_selected(&mut self, id: AtomId, value: bool) -> Result<()> {
        let idx = id.as_usize();
        if idx >= self.elements.len() {
            return Err(CoreError::InvalidAtomId(id.0));
        }
        let word = idx / 64;
        let bit = idx % 64;
        if word >= self.selected.len() {
            return Err(CoreError::Validation(
                "selected bitset uninitialized".into(),
            ));
        }
        if value {
            self.selected[word] |= 1u64 << bit;
        } else {
            self.selected[word] &= !(1u64 << bit);
        }
        Ok(())
    }

    pub fn is_hidden(&self, id: AtomId) -> Result<bool> {
        let idx = id.as_usize();
        if idx >= self.elements.len() {
            return Err(CoreError::InvalidAtomId(id.0));
        }
        let word = idx / 64;
        let bit = idx % 64;
        Ok(self.hidden.get(word).is_some_and(|w| (w >> bit) & 1 == 1))
    }

    pub fn set_hidden(&mut self, id: AtomId, value: bool) -> Result<()> {
        let idx = id.as_usize();
        if idx >= self.elements.len() {
            return Err(CoreError::InvalidAtomId(id.0));
        }
        let word = idx / 64;
        let bit = idx % 64;
        if word >= self.hidden.len() {
            return Err(CoreError::Validation("hidden bitset uninitialized".into()));
        }
        if value {
            self.hidden[word] |= 1u64 << bit;
        } else {
            self.hidden[word] &= !(1u64 << bit);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom_buffer_invariant() {
        // 0 长度
        let empty = AtomBuffer::new(0);
        assert!(empty.validate().is_ok());
        assert!(empty.get(AtomId(0)).is_err());

        // 1 长度与 65 长度（跨 64-bit word 边界）
        let mut buf = AtomBuffer::new(65);
        for i in 0..65usize {
            let id = buf
                .push(
                    PositionAngstrom([i as f64, 0.0, 0.0]),
                    ElementIndex(6),
                    1,
                    0,
                    0,
                )
                .unwrap();
            assert_eq!(id, AtomId::from_index(i).unwrap());
        }
        assert!(buf.validate().is_ok());
        assert_eq!(buf.selected.len(), 2);
        assert_eq!(buf.hidden.len(), 2);

        buf.set_selected(AtomId(64), true).unwrap();
        assert!(buf.get(AtomId(64)).unwrap().selected);
        assert!(!buf.get(AtomId(0)).unwrap().selected);
    }

    #[test]
    fn verify_f1_03_soa_consistency_and_negative_cases() {
        let mut buf = AtomBuffer::new(4);
        let id0 = buf
            .push(PositionAngstrom([1.0, 2.0, 3.0]), ElementIndex(6), 1, 0, 0)
            .unwrap();
        assert_eq!(id0, AtomId(0));

        // 反例 1：NaN 坐标 push 失败且不得破坏已有列长度一致性
        assert!(
            buf.push(
                PositionAngstrom([f64::NAN, 0.0, 0.0]),
                ElementIndex(6),
                1,
                0,
                0
            )
            .is_err()
        );
        assert_eq!(buf.len(), 1);
        assert!(buf.validate().is_ok());

        // 反例 2：越界 AtomId 与 usize::MAX 溢出
        assert!(buf.get(AtomId(1)).is_err());
        assert!(buf.set_selected(AtomId(99), true).is_err());
        assert!(AtomId::from_index(usize::MAX).is_err());

        // 反例 3：手动截断 SOA 某一列，validate 必须拒绝
        let mut broken = buf.clone();
        broken.name_indices.pop();
        assert!(broken.validate().is_err());

        let mut broken_bits = buf.clone();
        broken_bits.selected.clear();
        assert!(broken_bits.validate().is_err());
    }
}
