//! Selection — 原子与分子元素选择集及紧凑 BitVec 选择存储（F3-04 / P3-07 契约）
//!
//! - `SelectionSet`: 兼容 F3-04 / F4-02 的有序 AtomId 选择集
//! - `SelectionStore`: 面向百万级大体系的 BitVec (`Vec<u64>`) 选择与隐藏存储，
//!   提供 `select_all / clear / invert / by_element / by_residue / save_named_set / hide / isolate / undo / redo`，
//!   命名选择集严格按稳定 `AtomId` 保存，并提供密集场景高亮预算保护。

use crate::atom::AtomId;
use crate::molecule::Molecule;
use std::collections::{BTreeMap, BTreeSet};

/// 原子选择集管理器（F3-04 契约结构）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionSet {
    selected: BTreeSet<AtomId>,
}

impl SelectionSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置指定原子的选中状态（F3-04 契约函数）
    pub fn set(&mut self, id: AtomId, select: bool) {
        if select {
            self.selected.insert(id);
        } else {
            self.selected.remove(&id);
        }
    }

    /// 清空所有选中原子（F3-04 契约函数）
    pub fn clear(&mut self) {
        self.selected.clear();
    }

    /// 查询指定原子是否被选中
    pub fn is_selected(&self, id: AtomId) -> bool {
        self.selected.contains(&id)
    }

    /// 切换原子的选中状态
    pub fn toggle(&mut self, id: AtomId) -> bool {
        if self.selected.contains(&id) {
            self.selected.remove(&id);
            false
        } else {
            self.selected.insert(id);
            true
        }
    }

    /// 当前选中原子数量
    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// 获取选中原子的升序迭代器
    pub fn iter(&self) -> impl Iterator<Item = AtomId> + '_ {
        self.selected.iter().copied()
    }

    /// 单选唯一原子
    pub fn select_single(&mut self, id: AtomId) {
        self.selected.clear();
        self.selected.insert(id);
    }
}

/// 密集场景单帧高亮/UI 列表默认最大预算（避免为每个选中原子分配独立 UI 对象）
pub const DEFAULT_HIGHLIGHT_UI_BUDGET: usize = 4_096;

/// 紧凑位图 (`Vec<u64>`) 选择、可见性与软删除存储（P3-07 / P3-09 规范契约）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionStore {
    atom_count: usize,
    selected_bits: Vec<u64>,
    hidden_bits: Vec<u64>,
    soft_deleted_bits: Vec<u64>,
    named_sets: BTreeMap<String, Vec<AtomId>>,
    undo_stack: Vec<(Vec<u64>, Vec<u64>, Vec<u64>)>,
    redo_stack: Vec<(Vec<u64>, Vec<u64>, Vec<u64>)>,
}

impl SelectionStore {
    pub const MAX_UNDO_HISTORY: usize = 128;

    /// 创建指定原子数的空选择存储（位图仅占 `ceil(N/64) * 8` 字节）
    pub fn new(atom_count: usize) -> Self {
        let words = atom_count.div_ceil(64);
        Self {
            atom_count,
            selected_bits: vec![0u64; words],
            hidden_bits: vec![0u64; words],
            soft_deleted_bits: vec![0u64; words],
            named_sets: BTreeMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn atom_count(&self) -> usize {
        self.atom_count
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= Self::MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push((
            self.selected_bits.clone(),
            self.hidden_bits.clone(),
            self.soft_deleted_bits.clone(),
        ));
        self.redo_stack.clear();
    }

    fn mask_tail_bits(words: &mut [u64], atom_count: usize) {
        let rem = atom_count % 64;
        if rem != 0
            && let Some(last) = words.last_mut()
        {
            *last &= (1u64 << rem) - 1;
        }
    }

    /// 获取选中位图只读切片（便于与 golden bitset 精确对比）
    pub fn selected_bits(&self) -> &[u64] {
        &self.selected_bits
    }

    /// 获取隐藏位图只读切片
    pub fn hidden_bits(&self) -> &[u64] {
        &self.hidden_bits
    }

    pub fn is_selected(&self, id: AtomId) -> bool {
        let idx = id.as_usize();
        if idx >= self.atom_count {
            return false;
        }
        ((self.selected_bits[idx / 64] >> (idx % 64)) & 1) == 1
    }

    pub fn is_hidden(&self, id: AtomId) -> bool {
        let idx = id.as_usize();
        if idx >= self.atom_count {
            return false;
        }
        ((self.hidden_bits[idx / 64] >> (idx % 64)) & 1) == 1
    }

    pub fn set_selected(&mut self, id: AtomId, value: bool) -> bool {
        let idx = id.as_usize();
        if idx >= self.atom_count {
            return false;
        }
        let w = idx / 64;
        let b = idx % 64;
        if value {
            self.selected_bits[w] |= 1u64 << b;
        } else {
            self.selected_bits[w] &= !(1u64 << b);
        }
        true
    }

    pub fn selected_count(&self) -> usize {
        self.selected_bits
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum()
    }

    pub fn hidden_count(&self) -> usize {
        self.hidden_bits
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum()
    }

    pub fn visible_count(&self) -> usize {
        let mut hidden_or_deleted = 0usize;
        for (h, d) in self.hidden_bits.iter().zip(self.soft_deleted_bits.iter()) {
            hidden_or_deleted += (h | d).count_ones() as usize;
        }
        self.atom_count.saturating_sub(hidden_or_deleted)
    }

    /// 查询原子是否处于软删除标记（非破坏性，AtomId 不重排）
    pub fn is_soft_deleted(&self, id: AtomId) -> bool {
        let idx = id.as_usize();
        if idx >= self.atom_count {
            return false;
        }
        ((self.soft_deleted_bits[idx / 64] >> (idx % 64)) & 1) == 1
    }

    pub fn soft_deleted_count(&self) -> usize {
        self.soft_deleted_bits
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum()
    }

    /// 软删除当前选中原子（工程级标记，绝不修改源文件或重排 AtomId，且可撤销）
    pub fn soft_delete_selected(&mut self) -> usize {
        self.push_undo();
        let before = self.soft_deleted_count();
        for (d, s) in self
            .soft_deleted_bits
            .iter_mut()
            .zip(self.selected_bits.iter())
        {
            *d |= *s;
        }
        Self::mask_tail_bits(&mut self.soft_deleted_bits, self.atom_count);
        self.soft_deleted_count().saturating_sub(before)
    }

    /// 导出时仅输出未被软删除的原子稳定 AtomId（仅在导出阶段应用软删除）
    pub fn export_surviving_atom_ids(&self) -> Vec<AtomId> {
        let mut out = Vec::with_capacity(self.atom_count.saturating_sub(self.soft_deleted_count()));
        for idx in 0..self.atom_count {
            let id = AtomId(idx as u32);
            if !self.is_soft_deleted(id) {
                out.push(id);
            }
        }
        out
    }

    /// 获取全部软删除的原子 ID 列表（供 `.mproj` 工程持久化）
    pub fn soft_deleted_ids(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.soft_deleted_count());
        for idx in 0..self.atom_count {
            if self.is_soft_deleted(AtomId(idx as u32)) {
                out.push(idx as u32);
            }
        }
        out
    }

    /// 从工程文件恢复隐藏与软删除状态（绝不改变 AtomId）
    pub fn restore_visibility_and_soft_delete(&mut self, hidden: &[u32], soft_deleted: &[u32]) {
        self.hidden_bits.fill(0);
        self.soft_deleted_bits.fill(0);
        for &raw in hidden {
            let idx = raw as usize;
            if idx < self.atom_count {
                self.hidden_bits[idx / 64] |= 1u64 << (idx % 64);
            }
        }
        for &raw in soft_deleted {
            let idx = raw as usize;
            if idx < self.atom_count {
                self.soft_deleted_bits[idx / 64] |= 1u64 << (idx % 64);
            }
        }
    }

    /// 全选所有原子（记入撤销栈）
    pub fn select_all(&mut self) {
        self.push_undo();
        self.selected_bits.fill(u64::MAX);
        Self::mask_tail_bits(&mut self.selected_bits, self.atom_count);
    }

    /// 清空全部选择（记入撤销栈）
    pub fn clear(&mut self) {
        self.push_undo();
        self.selected_bits.fill(0);
    }

    /// 反选全部原子（记入撤销栈，严格屏蔽末尾越界填充位）
    pub fn invert(&mut self) {
        self.push_undo();
        for w in &mut self.selected_bits {
            *w = !*w;
        }
        Self::mask_tail_bits(&mut self.selected_bits, self.atom_count);
    }

    /// 按化学元素符号选择所有匹配原子
    pub fn by_element(&mut self, mol: &Molecule, symbol: &str) -> usize {
        self.push_undo();
        self.selected_bits.fill(0);
        let target = symbol.trim();
        if target.is_empty() {
            return 0;
        }
        let limit = self.atom_count.min(mol.atoms.len());
        let mut count = 0usize;
        for idx in 0..limit {
            if mol.atoms.elements[idx]
                .element()
                .symbol
                .eq_ignore_ascii_case(target)
            {
                self.selected_bits[idx / 64] |= 1u64 << (idx % 64);
                count += 1;
            }
        }
        count
    }

    /// 按残基名称选择所有匹配原子
    pub fn by_residue(&mut self, mol: &Molecule, res_name: &str) -> usize {
        self.push_undo();
        self.selected_bits.fill(0);
        let target = res_name.trim();
        if target.is_empty() {
            return 0;
        }
        let limit = self.atom_count.min(mol.atoms.len());
        let mut count = 0usize;
        for idx in 0..limit {
            let ri = mol.atoms.residue_indices[idx];
            if let Some(res) = mol.residues.get(ri)
                && res.res_name.eq_ignore_ascii_case(target)
            {
                self.selected_bits[idx / 64] |= 1u64 << (idx % 64);
                count += 1;
            }
        }
        count
    }

    /// 隐藏当前选中原子（非破坏性，AtomId 不变）
    pub fn hide_selected(&mut self) {
        self.push_undo();
        for (h, s) in self.hidden_bits.iter_mut().zip(self.selected_bits.iter()) {
            *h |= *s;
        }
        Self::mask_tail_bits(&mut self.hidden_bits, self.atom_count);
    }

    /// 隔离当前选中原子（隐藏一切未选中原子，非破坏性）
    pub fn isolate_selected(&mut self) {
        self.push_undo();
        for (h, s) in self.hidden_bits.iter_mut().zip(self.selected_bits.iter()) {
            *h = !*s;
        }
        Self::mask_tail_bits(&mut self.hidden_bits, self.atom_count);
    }

    /// 恢复显示全部隐藏原子
    pub fn unhide_all(&mut self) {
        self.push_undo();
        self.hidden_bits.fill(0);
    }

    /// 撤销最近一步选择/隐藏/隔离/软删除操作
    pub fn undo(&mut self) -> bool {
        let Some((prev_sel, prev_hid, prev_del)) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push((
            self.selected_bits.clone(),
            self.hidden_bits.clone(),
            self.soft_deleted_bits.clone(),
        ));
        self.selected_bits = prev_sel;
        self.hidden_bits = prev_hid;
        self.soft_deleted_bits = prev_del;
        true
    }

    /// 重做最近一步撤销的选择/隐藏/隔离/软删除操作
    pub fn redo(&mut self) -> bool {
        let Some((next_sel, next_hid, next_del)) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push((
            self.selected_bits.clone(),
            self.hidden_bits.clone(),
            self.soft_deleted_bits.clone(),
        ));
        self.selected_bits = next_sel;
        self.hidden_bits = next_hid;
        self.soft_deleted_bits = next_del;
        true
    }

    /// 将当前选择集按稳定 `AtomId` 保存为命名选择集
    pub fn save_named_set(&mut self, name: &str) -> Result<usize, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Named selection set name cannot be empty".to_string());
        }
        let ids = self.iter_selected();
        let len = ids.len();
        self.named_sets.insert(trimmed.to_string(), ids);
        Ok(len)
    }

    /// 加载已保存的命名选择集（按稳定 AtomId 恢复）
    pub fn load_named_set(&mut self, name: &str) -> bool {
        let Some(ids) = self.named_sets.get(name.trim()).cloned() else {
            return false;
        };
        self.push_undo();
        self.selected_bits.fill(0);
        for id in ids {
            self.set_selected(id, true);
        }
        true
    }

    pub fn named_set_ids(&self, name: &str) -> Option<&[AtomId]> {
        self.named_sets.get(name.trim()).map(Vec::as_slice)
    }

    pub fn named_set_names(&self) -> Vec<String> {
        self.named_sets.keys().cloned().collect()
    }

    /// 遍历全部选中原子的稳定 AtomId（升序）
    pub fn iter_selected(&self) -> Vec<AtomId> {
        let mut out = Vec::with_capacity(self.selected_count());
        for (word_idx, &word) in self.selected_bits.iter().enumerate() {
            let mut w = word;
            while w != 0 {
                let tz = w.trailing_zeros() as usize;
                let idx = word_idx * 64 + tz;
                if idx < self.atom_count {
                    out.push(AtomId(idx as u32));
                }
                w &= w - 1;
            }
        }
        out
    }

    /// 带预算上限提取高亮 AtomId 列表（防止超密集场景分配每原子独立 UI 对象）
    pub fn highlight_ids_bounded(&self, max_budget: usize) -> (Vec<AtomId>, bool) {
        let cap = max_budget.max(1);
        let total = self.selected_count();
        let mut out = Vec::with_capacity(total.min(cap));
        for (word_idx, &word) in self.selected_bits.iter().enumerate() {
            let mut w = word;
            while w != 0 {
                let tz = w.trailing_zeros() as usize;
                let idx = word_idx * 64 + tz;
                if idx < self.atom_count {
                    if out.len() >= cap {
                        return (out, true);
                    }
                    out.push(AtomId(idx as u32));
                }
                w &= w - 1;
            }
        }
        (out, false)
    }

    /// 导出为 `SelectionSet` 以便与现有渲染与拾取路径互通
    pub fn to_selection_set(&self) -> SelectionSet {
        let mut set = SelectionSet::new();
        for id in self.iter_selected() {
            set.set(id, true);
        }
        set
    }

    /// 从现有 `SelectionSet` 同步选中状态
    pub fn sync_from_selection_set(&mut self, set: &SelectionSet) {
        self.selected_bits.fill(0);
        for id in set.iter() {
            self.set_selected(id, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_selection_set_contracts() {
        let mut set = SelectionSet::new();
        assert!(set.is_empty());

        set.set(AtomId(10), true);
        assert!(set.is_selected(AtomId(10)));
        assert_eq!(set.len(), 1);

        set.set(AtomId(20), true);
        assert_eq!(set.len(), 2);

        set.set(AtomId(10), false);
        assert!(!set.is_selected(AtomId(10)));
        assert_eq!(set.len(), 1);

        set.clear();
        assert!(set.is_empty());
        assert!(!set.is_selected(AtomId(20)));

        // 1000 次高频选择与取消状态无漂移
        for i in 0..1000 {
            let id = AtomId(i as u32);
            set.set(id, true);
            assert!(set.is_selected(id));
            set.set(id, false);
            assert!(!set.is_selected(id));
        }
        assert!(set.is_empty());
    }
}
