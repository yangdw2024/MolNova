//! Selection — 原子与分子元素选择集
//!
//! 满足 F3-04 规范契约：
//! - `SelectionSet::set`
//! - `SelectionSet::clear`
//! - 稳定管理选中状态，支持高频点击切换与 1000+ 次循环无漂移

use crate::atom::AtomId;
use std::collections::BTreeSet;

/// 原子选择集管理器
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
