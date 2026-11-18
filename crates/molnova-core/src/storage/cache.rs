//! Cache — 固定预算 LRU Tile 缓存
//!
//! 满足 F5-03 规范契约：
//! - `CpuTileCache::load`
//! - 固定字节预算、LRU 逐出、hits/misses 统计与场景切换失效

use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone)]
pub struct CachedTile {
    pub tile_id: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct CpuTileCache {
    pub max_bytes: usize,
    pub used_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub scene_epoch: u64,
    entries: HashMap<u64, CachedTile>,
    lru_order: VecDeque<u64>,
}

impl CpuTileCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            used_bytes: 0,
            hits: 0,
            misses: 0,
            scene_epoch: 0,
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
        }
    }

    /// 切换场景时强制清空旧场景缓存，防止复用上一个场景的数据
    pub fn invalidate_scene(&mut self) {
        self.scene_epoch += 1;
        self.entries.clear();
        self.lru_order.clear();
        self.used_bytes = 0;
    }

    /// 加载指定 tile（命中直接返回并刷新 LRU；未命中通过 loader 加载并按预算逐出）(F5-03 契约方法)
    pub fn load<F>(&mut self, tile_id: u64, loader: F) -> Result<&CachedTile, String>
    where
        F: FnOnce(u64) -> Result<Vec<u8>, String>,
    {
        if self.entries.contains_key(&tile_id) {
            self.hits += 1;
            self.lru_order.retain(|&id| id != tile_id);
            self.lru_order.push_back(tile_id);
            return Ok(self.entries.get(&tile_id).unwrap());
        }

        self.misses += 1;
        let data = loader(tile_id)?;
        let size = data.len();

        while self.used_bytes + size > self.max_bytes {
            if let Some(evict_id) = self.lru_order.pop_front() {
                if let Some(old) = self.entries.remove(&evict_id) {
                    self.used_bytes = self.used_bytes.saturating_sub(old.bytes.len());
                }
            } else {
                break;
            }
        }

        self.used_bytes += size;
        self.lru_order.push_back(tile_id);
        self.entries.insert(
            tile_id,
            CachedTile {
                tile_id,
                bytes: data,
            },
        );
        Ok(self.entries.get(&tile_id).unwrap())
    }
}
