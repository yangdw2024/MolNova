//! Source Serial Mapping — 来源 5 字节 serial 标签到 AtomId 的多重映射

use crate::atom::AtomId;
use std::collections::HashMap;

/// 将 5 字节原始 serial 规范化为去空白的 ASCII 标签
pub fn normalize_raw_label(raw: &[u8; 5]) -> String {
    String::from_utf8_lossy(raw).trim().to_string()
}

/// 构造 `raw_label -> Vec<AtomId>` 多重映射（保留重复标签，不覆盖或丢弃原子）
pub fn build_raw_serial_multimap(source_serials: &[[u8; 5]]) -> HashMap<String, Vec<AtomId>> {
    let mut map: HashMap<String, Vec<AtomId>> = HashMap::with_capacity(source_serials.len());
    for (idx, raw) in source_serials.iter().enumerate() {
        let label = normalize_raw_label(raw);
        if label.is_empty() {
            continue;
        }
        if let Ok(id) = AtomId::from_index(idx) {
            map.entry(label).or_default().push(id);
        }
    }
    map
}

/// 统计存在重复（候选 AtomId 数 > 1）的源标签数量
pub fn count_duplicate_labels(multimap: &HashMap<String, Vec<AtomId>>) -> usize {
    multimap.values().filter(|ids| ids.len() > 1).count()
}
