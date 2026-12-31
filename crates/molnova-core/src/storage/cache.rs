//! Cache — 固定预算 LRU Tile 缓存与 P4-05 多池内存预算管理
//!
//! 满足 F5-03 与 P4-05 规范契约：
//! - `CpuTileCache::load`（固定字节预算、LRU 逐出、pinned selection ROI 保护、hits/misses/evictions/pinned_bytes 统计）
//! - `CacheBudget { hot_gpu_upload, precise_roi, index }`（默认 512MiB / 256MiB / 64MiB，可动态缩减）
//! - `TieredTileCache`：多池预算管理与取消/重开彻底释放，绝不将冷数据全量复制到常驻 Vec

use std::collections::{HashMap, HashSet, VecDeque};

/// 默认热上传 tile 缓存预算：512 MiB
pub const DEFAULT_HOT_GPU_UPLOAD_BUDGET: usize = 512 * 1024 * 1024;
/// 默认精确 ROI 缓存预算：256 MiB
pub const DEFAULT_PRECISE_ROI_BUDGET: usize = 256 * 1024 * 1024;
/// 默认空间/目录索引缓存预算：64 MiB
pub const DEFAULT_INDEX_BUDGET: usize = 64 * 1024 * 1024;
/// Windows Private Bytes 2 GiB 门槛
pub const PRIVATE_BYTES_2GB_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

/// P4-05 契约结构：三池内存预算配置（可按低内存机型动态缩减）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheBudget {
    pub hot_gpu_upload: usize,
    pub precise_roi: usize,
    pub index: usize,
}

impl Default for CacheBudget {
    fn default() -> Self {
        Self {
            hot_gpu_upload: DEFAULT_HOT_GPU_UPLOAD_BUDGET,
            precise_roi: DEFAULT_PRECISE_ROI_BUDGET,
            index: DEFAULT_INDEX_BUDGET,
        }
    }
}

impl CacheBudget {
    pub fn new(hot_gpu_upload: usize, precise_roi: usize, index: usize) -> Result<Self, String> {
        if hot_gpu_upload == 0 || precise_roi == 0 || index == 0 {
            return Err("all CacheBudget pools must be > 0 bytes".to_string());
        }
        Ok(Self {
            hot_gpu_upload,
            precise_roi,
            index,
        })
    }

    /// 按比例缩减预算（用于低内存机器或压力测试）
    pub fn scaled(&self, factor: f64) -> Result<Self, String> {
        if !factor.is_finite() || factor <= 0.0 || factor > 1.0 {
            return Err(format!(
                "invalid budget scale factor {factor}: must be in (0.0, 1.0]"
            ));
        }
        Ok(Self {
            hot_gpu_upload: ((self.hot_gpu_upload as f64) * factor).round().max(1024.0) as usize,
            precise_roi: ((self.precise_roi as f64) * factor).round().max(1024.0) as usize,
            index: ((self.index as f64) * factor).round().max(1024.0) as usize,
        })
    }

    pub fn total_bytes(&self) -> usize {
        self.hot_gpu_upload
            .saturating_add(self.precise_roi)
            .saturating_add(self.index)
    }
}

/// 单个缓存池的可观测遥测快照
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CachePoolStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub used_bytes: usize,
    pub pinned_bytes: usize,
    pub max_bytes: usize,
    pub resident_tiles: usize,
}

#[derive(Debug, Clone)]
pub struct CachedTile {
    pub tile_id: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct CpuTileCache {
    pub max_bytes: usize,
    pub used_bytes: usize,
    pub pinned_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub scene_epoch: u64,
    entries: HashMap<u64, CachedTile>,
    pinned: HashSet<u64>,
    lru_order: VecDeque<u64>,
}

impl CpuTileCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            used_bytes: 0,
            pinned_bytes: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
            scene_epoch: 0,
            entries: HashMap::new(),
            pinned: HashSet::new(),
            lru_order: VecDeque::new(),
        }
    }

    /// 切换场景时强制清空旧场景缓存，防止复用上一个场景的数据
    pub fn invalidate_scene(&mut self) {
        self.scene_epoch += 1;
        self.entries.clear();
        self.pinned.clear();
        self.lru_order.clear();
        self.used_bytes = 0;
        self.pinned_bytes = 0;
    }

    /// 取消加载或关闭/重开文件时释放全部缓存并收缩底层容器容量
    pub fn clear_and_shrink(&mut self) {
        self.invalidate_scene();
        self.entries.shrink_to_fit();
        self.pinned.shrink_to_fit();
        self.lru_order.shrink_to_fit();
    }

    /// 运行期缩减/调整内存预算并立即逐出非 pinned LRU 项至新上限内
    pub fn set_max_bytes(&mut self, new_max_bytes: usize) {
        self.max_bytes = new_max_bytes.max(1024);
        self.evict_unpinned_until(self.max_bytes);
    }

    /// 将已驻留的选区 ROI tile 固定，防止在常规视口切换中被 LRU 误逐出
    pub fn pin_tile(&mut self, tile_id: u64) -> Result<(), String> {
        let Some(tile) = self.entries.get(&tile_id) else {
            return Err(format!("cannot pin non-resident tile {tile_id}"));
        };
        if self.pinned.insert(tile_id) {
            self.pinned_bytes = self.pinned_bytes.saturating_add(tile.bytes.len());
        }
        Ok(())
    }

    /// 解除指定 tile 的 ROI 固定状态
    pub fn unpin_tile(&mut self, tile_id: u64) {
        if self.pinned.remove(&tile_id)
            && let Some(tile) = self.entries.get(&tile_id)
        {
            self.pinned_bytes = self.pinned_bytes.saturating_sub(tile.bytes.len());
        }
    }

    pub fn unpin_all(&mut self) {
        self.pinned.clear();
        self.pinned_bytes = 0;
    }

    pub fn is_pinned(&self, tile_id: u64) -> bool {
        self.pinned.contains(&tile_id)
    }

    pub fn contains(&self, tile_id: u64) -> bool {
        self.entries.contains_key(&tile_id)
    }

    pub fn resident_tile_count(&self) -> usize {
        self.entries.len()
    }

    pub fn stats(&self) -> CachePoolStats {
        CachePoolStats {
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            used_bytes: self.used_bytes,
            pinned_bytes: self.pinned_bytes,
            max_bytes: self.max_bytes,
            resident_tiles: self.entries.len(),
        }
    }

    fn evict_unpinned_until(&mut self, target_used_bytes: usize) {
        if self.used_bytes <= target_used_bytes {
            return;
        }
        let mut scanned = 0usize;
        let max_scan = self.lru_order.len();
        while self.used_bytes > target_used_bytes && scanned < max_scan {
            let Some(candidate) = self.lru_order.pop_front() else {
                break;
            };
            scanned += 1;
            if self.pinned.contains(&candidate) {
                // 跳过 pinned selection ROI，保留在队列尾部
                self.lru_order.push_back(candidate);
                continue;
            }
            if let Some(old) = self.entries.remove(&candidate) {
                self.used_bytes = self.used_bytes.saturating_sub(old.bytes.len());
                self.evictions += 1;
            }
        }
    }

    /// 加载指定 tile（命中直接返回并刷新 LRU；未命中通过 loader 加载并按预算逐出非 pinned 项）(F5-03 / P4-05 契约方法)
    pub fn load<F>(&mut self, tile_id: u64, loader: F) -> Result<&CachedTile, String>
    where
        F: FnOnce(u64) -> Result<Vec<u8>, String>,
    {
        if self.entries.contains_key(&tile_id) {
            self.hits += 1;
            self.lru_order.retain(|&id| id != tile_id);
            self.lru_order.push_back(tile_id);
            return self
                .entries
                .get(&tile_id)
                .ok_or_else(|| format!("tile {tile_id} missing from cache after contains_key"));
        }

        self.misses += 1;
        let data = loader(tile_id)?;
        let size = data.len();

        let target = self.max_bytes.saturating_sub(size);
        self.evict_unpinned_until(target);

        if !self.pinned.is_empty() && self.used_bytes + size > self.max_bytes {
            return Err(format!(
                "cache budget {} exhausted by pinned ROI ({} bytes); cannot fit tile {} ({} bytes)",
                self.max_bytes, self.pinned_bytes, tile_id, size
            ));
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
        self.entries
            .get(&tile_id)
            .ok_or_else(|| format!("tile {tile_id} missing from cache after insert"))
    }

    /// 加载并立即固定为选区 ROI tile（若剩余空间不足则拒绝且绝不挤掉其他 pinned 项）
    pub fn load_pinned<F>(&mut self, tile_id: u64, loader: F) -> Result<&CachedTile, String>
    where
        F: FnOnce(u64) -> Result<Vec<u8>, String>,
    {
        let _ = self.load(tile_id, loader)?;
        self.pin_tile(tile_id)?;
        self.entries
            .get(&tile_id)
            .ok_or_else(|| format!("tile {tile_id} missing from cache after pin"))
    }
}

/// 三池聚合遥测快照
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TieredCacheTelemetry {
    pub hot_gpu_upload: CachePoolStats,
    pub precise_roi: CachePoolStats,
    pub index: CachePoolStats,
}

impl TieredCacheTelemetry {
    pub fn total_used_bytes(&self) -> usize {
        self.hot_gpu_upload
            .used_bytes
            .saturating_add(self.precise_roi.used_bytes)
            .saturating_add(self.index.used_bytes)
    }

    pub fn total_pinned_bytes(&self) -> usize {
        self.hot_gpu_upload
            .pinned_bytes
            .saturating_add(self.precise_roi.pinned_bytes)
            .saturating_add(self.index.pinned_bytes)
    }

    pub fn total_evictions(&self) -> u64 {
        self.hot_gpu_upload
            .evictions
            .saturating_add(self.precise_roi.evictions)
            .saturating_add(self.index.evictions)
    }
}

/// P4-05 统一三池 CPU Tile 缓存管理器
#[derive(Debug)]
pub struct TieredTileCache {
    budget: CacheBudget,
    pub hot_gpu_upload: CpuTileCache,
    pub precise_roi: CpuTileCache,
    pub index: CpuTileCache,
}

impl TieredTileCache {
    pub fn new(budget: CacheBudget) -> Self {
        Self {
            budget,
            hot_gpu_upload: CpuTileCache::new(budget.hot_gpu_upload),
            precise_roi: CpuTileCache::new(budget.precise_roi),
            index: CpuTileCache::new(budget.index),
        }
    }

    pub fn budget(&self) -> CacheBudget {
        self.budget
    }

    pub fn reconfigure_budget(&mut self, new_budget: CacheBudget) {
        self.budget = new_budget;
        self.hot_gpu_upload.set_max_bytes(new_budget.hot_gpu_upload);
        self.precise_roi.set_max_bytes(new_budget.precise_roi);
        self.index.set_max_bytes(new_budget.index);
    }

    /// 取消加载或关闭/重开分子时释放全部三池内存
    pub fn release_all(&mut self) {
        self.hot_gpu_upload.clear_and_shrink();
        self.precise_roi.clear_and_shrink();
        self.index.clear_and_shrink();
    }

    pub fn telemetry(&self) -> TieredCacheTelemetry {
        TieredCacheTelemetry {
            hot_gpu_upload: self.hot_gpu_upload.stats(),
            precise_roi: self.precise_roi.stats(),
            index: self.index.stats(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_budget_validation_scaling_and_totals() {
        let def = CacheBudget::default();
        assert_eq!(def.hot_gpu_upload, DEFAULT_HOT_GPU_UPLOAD_BUDGET);
        assert_eq!(def.precise_roi, DEFAULT_PRECISE_ROI_BUDGET);
        assert_eq!(def.index, DEFAULT_INDEX_BUDGET);
        assert_eq!(
            def.total_bytes(),
            DEFAULT_HOT_GPU_UPLOAD_BUDGET + DEFAULT_PRECISE_ROI_BUDGET + DEFAULT_INDEX_BUDGET
        );

        assert!(CacheBudget::new(0, 1024, 1024).is_err());
        assert!(CacheBudget::new(1024, 0, 1024).is_err());
        assert!(CacheBudget::new(1024, 1024, 0).is_err());

        let b = CacheBudget::new(4096, 2048, 1024).unwrap();
        assert!(b.scaled(0.0).is_err());
        assert!(b.scaled(-0.5).is_err());
        assert!(b.scaled(1.1).is_err());
        assert!(b.scaled(f64::NAN).is_err());
        assert!(b.scaled(f64::INFINITY).is_err());

        let s = b.scaled(0.5).unwrap();
        assert_eq!(s.hot_gpu_upload, 2048);
        assert_eq!(s.precise_roi, 1024);
        assert_eq!(s.index, 1024); // floored to 1024
    }

    #[test]
    fn cpu_tile_cache_lru_eviction_pinning_and_scene_invalidation() {
        let mut cache = CpuTileCache::new(512);
        assert_eq!(cache.max_bytes, 1024); // floored to 1024

        assert!(cache.pin_tile(99).is_err());

        cache.load(1, |_| Ok(vec![1u8; 400])).unwrap();
        cache.load(2, |_| Ok(vec![2u8; 400])).unwrap();
        // Touch tile 1 so tile 2 becomes LRU
        let t1 = cache.load(1, |_| Err("must hit cache".into())).unwrap();
        assert_eq!(t1.bytes[0], 1);
        assert_eq!(cache.hits, 1);
        assert_eq!(cache.misses, 2);

        // Tile 3 (400 bytes) evicts tile 2 (LRU), keeps tile 1
        cache.load(3, |_| Ok(vec![3u8; 400])).unwrap();
        assert!(cache.contains(1));
        assert!(!cache.contains(2));
        assert!(cache.contains(3));
        assert_eq!(cache.evictions, 1);

        // Pin tile 1 and load pinned tile 4; tile 3 should be evicted, not tile 1
        cache.pin_tile(1).unwrap();
        assert!(cache.is_pinned(1));
        assert_eq!(cache.pinned_bytes, 400);
        cache.load_pinned(4, |_| Ok(vec![4u8; 400])).unwrap();
        assert!(cache.contains(1));
        assert!(cache.contains(4));
        assert!(!cache.contains(3));
        assert_eq!(cache.pinned_bytes, 800);

        // Exhausted by pinned ROI: 400-byte tile 5 rejected without evicting pinned tiles
        assert!(cache.load(5, |_| Ok(vec![5u8; 400])).is_err());
        assert!(cache.contains(1));
        assert!(cache.contains(4));
        assert_eq!(cache.resident_tile_count(), 2);

        // Unpin tile 1 allows budget shrinking to evict it
        cache.unpin_tile(1);
        assert!(!cache.is_pinned(1));
        assert_eq!(cache.pinned_bytes, 400);
        cache.unpin_all();
        assert_eq!(cache.pinned_bytes, 0);

        let before_epoch = cache.scene_epoch;
        cache.clear_and_shrink();
        assert_eq!(cache.scene_epoch, before_epoch + 1);
        assert_eq!(cache.resident_tile_count(), 0);
        assert_eq!(cache.used_bytes, 0);
        assert_eq!(cache.pinned_bytes, 0);
    }

    #[test]
    fn tiered_tile_cache_reconfigure_telemetry_and_release_all() {
        let budget = CacheBudget::new(2048, 2048, 2048).unwrap();
        let mut tiered = TieredTileCache::new(budget);
        assert_eq!(tiered.budget(), budget);

        tiered.hot_gpu_upload.load(1, |_| Ok(vec![0u8; 1024])).unwrap();
        tiered.hot_gpu_upload.load(2, |_| Ok(vec![0u8; 1024])).unwrap();
        tiered.precise_roi.load_pinned(10, |_| Ok(vec![0u8; 512])).unwrap();
        tiered.index.load(20, |_| Ok(vec![0u8; 256])).unwrap();

        let snap = tiered.telemetry();
        assert_eq!(snap.total_used_bytes(), 2816);
        assert_eq!(snap.total_pinned_bytes(), 512);
        assert_eq!(snap.total_evictions(), 0);

        // Shrink hot pool to 1024 -> evicts tile 1
        let small = CacheBudget::new(1024, 1024, 1024).unwrap();
        tiered.reconfigure_budget(small);
        assert_eq!(tiered.budget(), small);
        assert_eq!(tiered.telemetry().total_evictions(), 1);
        assert!(!tiered.hot_gpu_upload.contains(1));
        assert!(tiered.hot_gpu_upload.contains(2));

        tiered.release_all();
        let after = tiered.telemetry();
        assert_eq!(after.total_used_bytes(), 0);
        assert_eq!(after.total_pinned_bytes(), 0);
        assert_eq!(tiered.hot_gpu_upload.scene_epoch, 1);
        assert_eq!(tiered.precise_roi.scene_epoch, 1);
        assert_eq!(tiered.index.scene_epoch, 1);
    }
}
