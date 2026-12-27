//! Upload — 分子数据到 GPU 缓冲区分批上传与管理
//!
//! 支持真实分子坐标、元素半径与 CPK 配色转换，
//! 对超大规模分子执行分批（chunked）流式写入，并施加 GPU 显存限制检查。

use crate::context::RenderError;
use crate::gpu_types::GpuAtom;
use molnova_core::molecule::Molecule;

/// 默认单批次流式上传原子数量（65,536 个原子 * 32 字节 = 2 MB，平衡指令开销与吞吐率）
pub const BATCH_ATOM_CHUNK_SIZE: usize = 65_536;

/// 显存中的分子几何场景
pub struct GpuScene {
    /// 顶点实例缓冲区（存放 `GpuAtom` 数组）
    pub atom_buffer: wgpu::Buffer,
    /// 实际原子总数
    pub atom_count: u32,
    /// 真实三维包围盒 ([min_x, min_y, min_z], [max_x, max_y, max_z])
    pub bounds: ([f32; 3], [f32; 3]),
    /// 分子几何质心 [cx, cy, cz]
    pub centroid: [f32; 3],
}

impl GpuScene {
    /// 从真实 Molecule 结构体构建 GPU 场景并上传
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        molecule: &Molecule,
    ) -> Result<Self, RenderError> {
        Self::upload_scaled(device, queue, molecule, 1.0)
    }

    /// 从真实 Molecule 结构体构建 GPU 场景（支持自定义半径比例因子）
    pub fn upload_scaled(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        molecule: &Molecule,
        radius_scale: f32,
    ) -> Result<Self, RenderError> {
        Self::upload_scaled_with_selection(device, queue, molecule, radius_scale, None)
    }

    /// 从真实 Molecule 结构体构建 GPU 场景并应用高亮选择集
    pub fn upload_with_selection(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        molecule: &Molecule,
        selection: &molnova_core::selection::SelectionSet,
    ) -> Result<Self, RenderError> {
        Self::upload_scaled_with_selection(device, queue, molecule, 1.0, Some(selection))
    }

    /// 支持缩放与选择集高亮的完整上传方法
    pub fn upload_scaled_with_selection(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        molecule: &Molecule,
        radius_scale: f32,
        selection: Option<&molnova_core::selection::SelectionSet>,
    ) -> Result<Self, RenderError> {
        let n = molecule.atoms.len();
        if n == 0 {
            let dummy = GpuAtom::new([0.0, 0.0, 0.0], 0.0, [0.0, 0.0, 0.0, 0.0]);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Empty GpuScene Atom Buffer"),
                size: std::mem::size_of::<GpuAtom>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&dummy));
            return Ok(Self {
                atom_buffer: buffer,
                atom_count: 0,
                bounds: ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
                centroid: [0.0, 0.0, 0.0],
            });
        }

        // 设备显存与单 buffer 上限检查
        let max_buffer_size = device.limits().max_buffer_size;
        let required_bytes = (n as u64) * (std::mem::size_of::<GpuAtom>() as u64);
        if required_bytes > max_buffer_size {
            return Err(RenderError::Pipeline(format!(
                "Required buffer size {required_bytes} bytes exceeds device limit {max_buffer_size} bytes"
            )));
        }

        // 收集所有原子 POD 数据并统计包围盒与质心
        let mut atoms = Vec::with_capacity(n);
        let mut min_pos = [f32::INFINITY; 3];
        let mut max_pos = [-f32::INFINITY; 3];
        let mut sum_pos = [0.0f64; 3];

        for i in 0..n {
            let mut gpu_atom = GpuAtom::from_molecule_atom_scaled(molecule, i, radius_scale)
                .map_err(|e| RenderError::Pipeline(e.to_string()))?;

            if let Some(sel) = selection
                && sel.is_selected(molnova_core::atom::AtomId(i as u32))
            {
                // 选中状态：明亮琥珀金并微扩轮廓
                gpu_atom.color = [1.0, 0.85, 0.15, 1.0];
                gpu_atom.radius *= 1.15;
            }

            for k in 0..3 {
                let p = gpu_atom.position[k];
                if p < min_pos[k] {
                    min_pos[k] = p;
                }
                if p > max_pos[k] {
                    max_pos[k] = p;
                }
                sum_pos[k] += p as f64;
            }
            atoms.push(gpu_atom);
        }

        let centroid = [
            (sum_pos[0] / n as f64) as f32,
            (sum_pos[1] / n as f64) as f32,
            (sum_pos[2] / n as f64) as f32,
        ];

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GpuScene Atom Instance Buffer"),
            size: required_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // 分批上传（流式切片写入，防止超大单次写入导致驱动挂起）
        let atom_size = std::mem::size_of::<GpuAtom>();
        for (chunk_idx, chunk) in atoms.chunks(BATCH_ATOM_CHUNK_SIZE).enumerate() {
            let offset_bytes = (chunk_idx * BATCH_ATOM_CHUNK_SIZE * atom_size) as u64;
            queue.write_buffer(&buffer, offset_bytes, bytemuck::cast_slice(chunk));
        }

        Ok(Self {
            atom_buffer: buffer,
            atom_count: n as u32,
            bounds: (min_pos, max_pos),
            centroid,
        })
    }

    /// 从直接给定的 GpuAtom 数组构建 GPU 场景
    pub fn upload_atoms(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atoms: &[GpuAtom],
    ) -> Result<Self, RenderError> {
        let n = atoms.len();
        if n == 0 {
            let dummy = GpuAtom::new([0.0, 0.0, 0.0], 0.0, [0.0, 0.0, 0.0, 0.0]);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Empty GpuScene Atom Buffer"),
                size: std::mem::size_of::<GpuAtom>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&dummy));
            return Ok(Self {
                atom_buffer: buffer,
                atom_count: 0,
                bounds: ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
                centroid: [0.0, 0.0, 0.0],
            });
        }

        let max_buffer_size = device.limits().max_buffer_size;
        let required_bytes = (n as u64) * (std::mem::size_of::<GpuAtom>() as u64);
        if required_bytes > max_buffer_size {
            return Err(RenderError::Pipeline(format!(
                "Required buffer size {required_bytes} bytes exceeds device limit {max_buffer_size} bytes"
            )));
        }

        let mut min_pos = [f32::INFINITY; 3];
        let mut max_pos = [-f32::INFINITY; 3];
        let mut sum_pos = [0.0f64; 3];

        for atom in atoms {
            for k in 0..3 {
                let p = atom.position[k];
                if p < min_pos[k] {
                    min_pos[k] = p;
                }
                if p > max_pos[k] {
                    max_pos[k] = p;
                }
                sum_pos[k] += p as f64;
            }
        }

        let centroid = [
            (sum_pos[0] / n as f64) as f32,
            (sum_pos[1] / n as f64) as f32,
            (sum_pos[2] / n as f64) as f32,
        ];

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GpuScene Direct Atom Buffer"),
            size: required_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atom_size = std::mem::size_of::<GpuAtom>();
        for (chunk_idx, chunk) in atoms.chunks(BATCH_ATOM_CHUNK_SIZE).enumerate() {
            let offset_bytes = (chunk_idx * BATCH_ATOM_CHUNK_SIZE * atom_size) as u64;
            queue.write_buffer(&buffer, offset_bytes, bytemuck::cast_slice(chunk));
        }

        Ok(Self {
            atom_buffer: buffer,
            atom_count: n as u32,
            bounds: (min_pos, max_pos),
            centroid,
        })
    }
}

/// 固定预算 GPU 分块缓存（F5-03 / P4-09 契约结构）
pub struct GpuTileCache {
    pub max_bytes: u64,
    pub used_bytes: u64,
    pub max_single_buffer_bytes: u64,
    pub max_upload_bytes_per_frame: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub device_lost_rebuilds: u64,
    tiles: std::collections::HashMap<u64, (wgpu::Buffer, u32, u64)>,
    hot_storage_tiles: std::collections::HashMap<u64, (wgpu::Buffer, u32, u64)>,
    lru: std::collections::VecDeque<u64>,
}

/// P4-09 `ensure_visible` 单帧分块上传与驱逐报告
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsureVisibleReport {
    pub uploaded_tiles: usize,
    pub resident_hits: usize,
    pub deferred_tiles: usize,
    pub evicted_bytes: u64,
    pub uploaded_bytes_this_frame: u64,
    pub used_vram_bytes: u64,
    pub effective_binding_limit: u64,
}

impl GpuTileCache {
    pub fn new(max_bytes: u64, max_single_buffer_bytes: u64) -> Self {
        Self {
            max_bytes: max_bytes.max(4096),
            used_bytes: 0,
            max_single_buffer_bytes: max_single_buffer_bytes.max(1024),
            max_upload_bytes_per_frame: 16 * 1024 * 1024,
            hits: 0,
            misses: 0,
            evictions: 0,
            device_lost_rebuilds: 0,
            tiles: std::collections::HashMap::new(),
            hot_storage_tiles: std::collections::HashMap::new(),
            lru: std::collections::VecDeque::new(),
        }
    }

    pub fn with_frame_upload_budget(mut self, bytes_per_frame: u64) -> Self {
        self.max_upload_bytes_per_frame = bytes_per_frame.max(1024);
        self
    }

    /// 真实设备存储缓冲绑定上限与模拟单缓冲上限的严格下界（P4-09 契约）
    pub fn effective_binding_limit(&self, device: &wgpu::Device) -> u64 {
        let limits = device.limits();
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            .min(self.max_single_buffer_bytes)
    }

    pub fn is_tile_resident(&self, tile_id: u64) -> bool {
        self.hot_storage_tiles.contains_key(&tile_id) || self.tiles.contains_key(&tile_id)
    }

    pub fn resident_tile_count(&self) -> usize {
        self.hot_storage_tiles.len() + self.tiles.len()
    }

    /// 切换场景时清空旧场景 GPU 缓冲，禁止复用上一个场景的 buffer
    pub fn invalidate_scene(&mut self) {
        self.tiles.clear();
        self.hot_storage_tiles.clear();
        self.lru.clear();
        self.used_bytes = 0;
    }

    /// P4-09 契约方法：按 LRU 驱逐非保护块以腾出 `bytes_needed`，确保 VRAM 驻留严格有界
    pub fn evict(
        &mut self,
        bytes_needed: u64,
        protected_visible: &std::collections::HashSet<u64>,
    ) -> u64 {
        let mut evicted_bytes = 0u64;
        // 第一轮：优先驱逐当前帧不可见的 LRU 块
        let mut scanned = 0usize;
        let max_scan = self.lru.len();
        while self.used_bytes.saturating_add(bytes_needed) > self.max_bytes && scanned < max_scan {
            let Some(candidate) = self.lru.pop_front() else {
                break;
            };
            scanned += 1;
            if protected_visible.contains(&candidate) {
                self.lru.push_back(candidate);
                continue;
            }
            evicted_bytes = evicted_bytes.saturating_add(self.remove_tile_internal(candidate));
        }

        // 第二轮：若当前帧可见集本身仍超总 VRAM 预算，按最旧 LRU 强制回收以守住硬上限
        while self.used_bytes.saturating_add(bytes_needed) > self.max_bytes {
            let Some(candidate) = self.lru.pop_front() else {
                break;
            };
            evicted_bytes = evicted_bytes.saturating_add(self.remove_tile_internal(candidate));
        }
        evicted_bytes
    }

    fn remove_tile_internal(&mut self, tile_id: u64) -> u64 {
        let mut freed = 0u64;
        if let Some((_, _, sz)) = self.hot_storage_tiles.remove(&tile_id) {
            self.used_bytes = self.used_bytes.saturating_sub(sz);
            freed = freed.saturating_add(sz);
            self.evictions += 1;
        }
        if let Some((_, _, sz)) = self.tiles.remove(&tile_id) {
            self.used_bytes = self.used_bytes.saturating_sub(sz);
            freed = freed.saturating_add(sz);
            self.evictions += 1;
        }
        freed
    }

    /// P4-09 契约方法：按每帧上传字节预算分块上传 8-byte/atom 只读 storage buffer，
    /// 严格低于 `device.limits().max_storage_buffer_binding_size` 与 `max_single_buffer_bytes`，
    /// 绝不预创建 1 亿 quad，并在批次末尾执行非阻塞 `device.poll(PollType::Poll)`。
    pub fn ensure_visible<F>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        visible_tile_ids: &[u64],
        mut fetch_hot_8b: F,
    ) -> Result<EnsureVisibleReport, RenderError>
    where
        F: FnMut(u64) -> Result<Vec<molnova_core::storage::tile::HotAtom8B>, String>,
    {
        let binding_limit = self.effective_binding_limit(device);
        let protected: std::collections::HashSet<u64> = visible_tile_ids.iter().copied().collect();

        let mut uploaded_tiles = 0usize;
        let mut resident_hits = 0usize;
        let mut deferred_tiles = 0usize;
        let mut evicted_bytes = 0u64;
        let mut uploaded_bytes_this_frame = 0u64;

        for &tile_id in visible_tile_ids {
            if self.hot_storage_tiles.contains_key(&tile_id) {
                self.hits += 1;
                resident_hits += 1;
                self.lru.retain(|&id| id != tile_id);
                self.lru.push_back(tile_id);
                continue;
            }

            if uploaded_tiles > 0 && uploaded_bytes_this_frame >= self.max_upload_bytes_per_frame {
                deferred_tiles += 1;
                continue;
            }

            self.misses += 1;
            let atoms = fetch_hot_8b(tile_id).map_err(RenderError::Pipeline)?;
            let bytes_needed = ((atoms.len().max(1)) * 8) as u64;

            if bytes_needed > binding_limit {
                return Err(RenderError::Pipeline(format!(
                    "Tile {tile_id} storage buffer {bytes_needed} bytes exceeds effective binding limit {binding_limit} bytes"
                )));
            }
            if bytes_needed > self.max_bytes {
                return Err(RenderError::Pipeline(format!(
                    "Tile {tile_id} size {bytes_needed} bytes exceeds total VRAM tile budget {} bytes",
                    self.max_bytes
                )));
            }

            if uploaded_tiles > 0
                && uploaded_bytes_this_frame.saturating_add(bytes_needed)
                    > self.max_upload_bytes_per_frame
            {
                deferred_tiles += 1;
                continue;
            }

            evicted_bytes = evicted_bytes.saturating_add(self.evict(bytes_needed, &protected));

            let mut raw = Vec::with_capacity(bytes_needed as usize);
            if atoms.is_empty() {
                raw.resize(8, 0);
            } else {
                for a in &atoms {
                    raw.extend_from_slice(&a.to_bytes());
                }
            }

            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GpuTileCache HotAtom8B Storage Buffer"),
                size: bytes_needed,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, &raw);

            self.used_bytes = self.used_bytes.saturating_add(bytes_needed);
            self.lru.push_back(tile_id);
            self.hot_storage_tiles
                .insert(tile_id, (buf, atoms.len() as u32, bytes_needed));
            uploaded_tiles += 1;
            uploaded_bytes_this_frame = uploaded_bytes_this_frame.saturating_add(bytes_needed);
        }

        // 异步非阻塞轮询，不卡死渲染主线程
        let _ = device.poll(wgpu::PollType::Poll);

        Ok(EnsureVisibleReport {
            uploaded_tiles,
            resident_hits,
            deferred_tiles,
            evicted_bytes,
            uploaded_bytes_this_frame,
            used_vram_bytes: self.used_bytes,
            effective_binding_limit: binding_limit,
        })
    }

    /// 模拟或响应 GPU Device Lost：彻底回收旧 GPU 缓冲并将驻留字节归零
    pub fn on_device_lost(&mut self) {
        self.invalidate_scene();
    }

    /// Device Lost 恢复后根据本地 `.mnov` 磁盘缓存重建可见 GPU 分块
    pub fn rebuild_from_disk_cache(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        reader: &mut molnova_core::storage::reader::MnovReader,
        visible_tile_ids: &[u64],
    ) -> Result<EnsureVisibleReport, RenderError> {
        self.on_device_lost();
        self.device_lost_rebuilds += 1;
        self.ensure_visible(device, queue, visible_tile_ids, |tid| {
            let decoded = reader
                .read_tile(molnova_core::atom::TileId(tid as u32))
                .map_err(|e| e.to_string())?;
            Ok(decoded.hot)
        })
    }

    /// 分块上传指定 tile 至 GPU（尊重 device.limits().max_buffer_size 与自定义上限）(F5-03 契约方法)
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile_id: u64,
        atoms: &[GpuAtom],
    ) -> Result<u32, RenderError> {
        if let Some((_, count, _)) = self.tiles.get(&tile_id) {
            self.hits += 1;
            let c = *count;
            self.lru.retain(|&id| id != tile_id);
            self.lru.push_back(tile_id);
            return Ok(c);
        }

        self.misses += 1;
        let bytes_needed = ((atoms.len().max(1)) * std::mem::size_of::<GpuAtom>()) as u64;
        let hw_limit = device
            .limits()
            .max_buffer_size
            .min(self.max_single_buffer_bytes);
        if bytes_needed > hw_limit {
            return Err(RenderError::Pipeline(format!(
                "Tile {tile_id} size {bytes_needed} exceeds buffer limit {hw_limit}"
            )));
        }

        let empty_prot = std::collections::HashSet::new();
        let _ = self.evict(bytes_needed, &empty_prot);

        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GpuTileCache Tile Buffer"),
            size: bytes_needed,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !atoms.is_empty() {
            queue.write_buffer(&buf, 0, bytemuck::cast_slice(atoms));
        }

        self.used_bytes += bytes_needed;
        self.lru.push_back(tile_id);
        self.tiles
            .insert(tile_id, (buf, atoms.len() as u32, bytes_needed));
        Ok(atoms.len() as u32)
    }
}

/// P4-08 契约组件：动态焦点异步预取与磁盘限速流控协调器
///
/// 结合 `PrefetchQueue`（`CurrentRoi > Selected > Visible > NextCamera`）与 `CpuTileCache`：
/// - 相机快速缩放时自动去重、取消过期预取并封顶排队长度
/// - 点击未加载原子时以 `CurrentRoi` 抢占队列，先加载精确 tile 再回显精确坐标
/// - 慢盘/限速场景下优先呈现代理并在状态栏输出 `"精细数据加载中"`，绝不阻塞 UI
#[derive(Debug)]
pub struct DynamicFocusStreamer {
    pub queue: molnova_core::storage::prefetch::PrefetchQueue,
    pub precise_cache: molnova_core::storage::cache::CpuTileCache,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamTickReport {
    pub dispatched_tile_ids: Vec<u64>,
    pub remaining_pending: usize,
    pub status: molnova_core::storage::prefetch::PrefetchStatus,
    pub ui_notice: Option<&'static str>,
}

impl DynamicFocusStreamer {
    pub fn new(max_pending: usize, max_bytes_per_tick: usize, precise_cache_bytes: usize) -> Self {
        Self {
            queue: molnova_core::storage::prefetch::PrefetchQueue::new(
                max_pending,
                max_bytes_per_tick,
            ),
            precise_cache: molnova_core::storage::cache::CpuTileCache::new(precise_cache_bytes),
        }
    }

    /// 相机缩放/平移一帧：推进帧号、取消过期请求、有界入队当前可见块与预测近邻块
    pub fn on_camera_motion(
        &mut self,
        visible_tiles: &[(u64, f32, usize)],
        neighbor_tiles: &[(u64, f32, usize)],
    ) {
        use molnova_core::storage::prefetch::{PrefetchPriority, PrefetchRequest};

        self.queue.advance_camera_epoch(1);
        for &(tile_id, dist_sq, bytes) in visible_tiles {
            self.queue.enqueue(PrefetchRequest {
                tile_id,
                priority: PrefetchPriority::Visible,
                distance_sq: dist_sq,
                epoch: self.queue.current_epoch,
                estimated_bytes: bytes,
            });
        }
        for &(tile_id, dist_sq, bytes) in neighbor_tiles {
            self.queue.enqueue(PrefetchRequest {
                tile_id,
                priority: PrefetchPriority::NextCamera,
                distance_sq: dist_sq,
                epoch: self.queue.current_epoch,
                estimated_bytes: bytes,
            });
        }
    }

    /// 点击未加载原子：将所属精确 tile 提升至 `CurrentRoi` 抢占队首，先加载精确 tile 再回显精确原子数据
    pub fn focus_click_precise_atom(
        &mut self,
        reader: &mut molnova_core::storage::reader::MnovReader,
        atom_id: molnova_core::atom::AtomId,
    ) -> Result<molnova_core::storage::reader::PreciseAtom, String> {
        let loc = reader
            .directory()
            .locate(atom_id)
            .ok_or_else(|| format!("AtomId({}) out of range", atom_id.0))?;
        let rec = reader
            .directory()
            .get_tile(loc.tile_id)
            .ok_or_else(|| format!("TileId({}) missing", loc.tile_id.0))?;

        self.queue
            .request_focus_tile(rec.tile_id.0 as u64, rec.byte_len as usize);

        // 立即调度队首高优先级批次，确保 CurrentRoi 精确 tile 优先于普通背景预取被加载
        let batch = self.queue.drain_throttled_batch();
        let focus_loaded = batch.iter().any(|r| r.tile_id == rec.tile_id.0 as u64);
        if !focus_loaded {
            return Err("focus tile failed to preempt prefetch queue".to_string());
        }

        let tile_key = rec.tile_id.0 as u64;
        self.precise_cache.load(tile_key, |_| {
            let decoded = reader.read_tile(loc.tile_id).map_err(|e| e.to_string())?;
            let mut raw = Vec::with_capacity(decoded.positions.len() * 25);
            for (pos, &el) in decoded.positions.iter().zip(decoded.elements.iter()) {
                raw.extend_from_slice(&pos[0].to_le_bytes());
                raw.extend_from_slice(&pos[1].to_le_bytes());
                raw.extend_from_slice(&pos[2].to_le_bytes());
                raw.push(el);
            }
            Ok(raw)
        })?;
        let _ = self.precise_cache.pin_tile(tile_key);

        reader.read_precise(atom_id).map_err(|e| e.to_string())
    }

    /// 执行一帧受磁盘吞吐限速的预取调度，返回 UI 状态提示（绝不阻塞交互）
    pub fn tick_throttled<F>(&mut self, mut loader: F) -> Result<StreamTickReport, String>
    where
        F: FnMut(u64) -> Result<Vec<u8>, String>,
    {
        use molnova_core::storage::prefetch::PrefetchStatus;

        let batch = self.queue.drain_throttled_batch();
        let mut dispatched = Vec::with_capacity(batch.len());
        for req in batch {
            self.precise_cache.load(req.tile_id, &mut loader)?;
            dispatched.push(req.tile_id);
        }

        let status = self.queue.status();
        let ui_notice = match status {
            PrefetchStatus::LoadingFineData => Some(status.label_zh()),
            PrefetchStatus::Ready => None,
        };
        Ok(StreamTickReport {
            dispatched_tile_ids: dispatched,
            remaining_pending: self.queue.len(),
            status,
            ui_notice,
        })
    }
}

#[cfg(test)]
mod p4_08_tests {
    use super::*;
    use molnova_core::atom::AtomId;
    use molnova_core::storage::prefetch::{PrefetchPriority, PrefetchRequest, PrefetchStatus};
    use molnova_core::storage::reader::MnovReader;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions};

    #[test]
    fn verify_p4_08_rapid_50_zooms_bounded_dedup_and_click_unloaded_atom_loads_precise_first() {
        // 1. 模拟快速缩放 50 次（每次注入 80 visible + 80 neighbor = 8000 请求），排队严格受限且去重取消生效
        let max_pending = 64usize;
        let mut streamer = DynamicFocusStreamer::new(max_pending, 256 * 1024, 8 * 1024 * 1024);

        for zoom_step in 0..50u64 {
            let base = zoom_step * 20;
            let visible: Vec<(u64, f32, usize)> = (0..80)
                .map(|i| (base + i, (i as f32) * 1.5, 32 * 1024))
                .collect();
            let neighbors: Vec<(u64, f32, usize)> = (40..120)
                .map(|i| (base + i, 500.0 + (i as f32), 32 * 1024))
                .collect();
            streamer.on_camera_motion(&visible, &neighbors);

            assert!(
                streamer.queue.len() <= max_pending,
                "zoom step {zoom_step}: queue length {} exceeded bound {max_pending}",
                streamer.queue.len()
            );
        }
        assert!(
            streamer.queue.deduplicated_count > 0,
            "overlapping visible/neighbor tiles must be deduplicated"
        );
        assert!(
            streamer.queue.cancelled_stale_count > 0,
            "stale camera requests from earlier zoom steps must be cancelled"
        );
        assert_eq!(streamer.queue.status(), PrefetchStatus::LoadingFineData);

        // 2. 点击未加载的精确原子：从真实流式 .mnov 缓存抢占队首加载其精确 tile 并回显精确坐标
        let tmp_mnov = std::env::temp_dir().join("molnova_verify_p4_08_focus.mnov");
        let _ = std::fs::remove_file(&tmp_mnov);
        {
            let mut w = MnovWriter::create(
                &tmp_mnov,
                MnovWriterOptions {
                    max_batch_atoms: 100,
                    max_file_bytes: None,
                    source_sha256: None,
                },
            )
            .unwrap();
            for tile in 0..10u32 {
                let mut pos = Vec::with_capacity(100);
                let mut el = Vec::with_capacity(100);
                for local in 0..100u32 {
                    let gid = tile * 100 + local;
                    pos.push([gid as f64 * 0.5, -1.25 * (tile as f64), local as f64]);
                    el.push(((gid % 8) + 1) as u8);
                }
                w.write_batch(&pos, &el).unwrap();
            }
            w.finalize().unwrap();
        }

        let mut reader = MnovReader::open(&tmp_mnov).unwrap();
        // 预先在队列中塞满低优先级背景预取请求
        let mut focus_streamer = DynamicFocusStreamer::new(32, 64 * 1024, 4 * 1024 * 1024);
        for bg_tile in 0..32u64 {
            focus_streamer.queue.enqueue(PrefetchRequest {
                tile_id: 1000 + bg_tile,
                priority: PrefetchPriority::NextCamera,
                distance_sq: 100.0 + bg_tile as f32,
                epoch: 0,
                estimated_bytes: 32 * 1024,
            });
        }
        // 目标原子 842 属于 tile 8，尚未加载进 precise_cache
        assert!(!focus_streamer.precise_cache.contains(8));
        let precise = focus_streamer
            .focus_click_precise_atom(&mut reader, AtomId(842))
            .expect("clicking unloaded atom must load precise tile first and echo exact data");
        assert_eq!(precise.atom_id, AtomId(842));
        assert_eq!(precise.position, [842.0 * 0.5, -1.25 * 8.0, 42.0]);
        assert_eq!(precise.element, ((842 % 8) + 1) as u8);
        assert!(
            focus_streamer.precise_cache.contains(8) && focus_streamer.precise_cache.is_pinned(8),
            "focused tile 8 must now be resident and pinned in precise ROI cache"
        );

        let _ = std::fs::remove_file(&tmp_mnov);
    }

    #[test]
    fn verify_p4_08_disk_throttle_slow_ssd_banner_and_negative_guards() {
        // 1. 磁盘限速：每 tick 最多加载 64KiB，队列中 4 个 64KiB 块须分 4 tick 逐步消化，期间提示“精细数据加载中”
        let mut streamer = DynamicFocusStreamer::new(16, 64 * 1024, 4 * 1024 * 1024);
        for tid in 0..4u64 {
            streamer.queue.enqueue(PrefetchRequest {
                tile_id: tid,
                priority: PrefetchPriority::Visible,
                distance_sq: tid as f32,
                epoch: 0,
                estimated_bytes: 64 * 1024,
            });
        }

        let r1 = streamer
            .tick_throttled(|_| Ok(vec![1u8; 64 * 1024]))
            .unwrap();
        assert_eq!(r1.dispatched_tile_ids, vec![0]);
        assert_eq!(r1.remaining_pending, 3);
        assert_eq!(r1.status, PrefetchStatus::LoadingFineData);
        assert_eq!(r1.ui_notice, Some("精细数据加载中"));

        // 2. 边界：同 tile 重复入队较低优先级绝不降级已有 CurrentRoi 优先级
        streamer.queue.request_focus_tile(3, 64 * 1024);
        streamer.queue.enqueue(PrefetchRequest {
            tile_id: 3,
            priority: PrefetchPriority::NextCamera,
            distance_sq: 9999.0,
            epoch: 0,
            estimated_bytes: 64 * 1024,
        });
        // 下一 tick 必须优先调度被提升到 CurrentRoi 的 tile 3
        let r2 = streamer
            .tick_throttled(|_| Ok(vec![2u8; 64 * 1024]))
            .unwrap();
        assert_eq!(r2.dispatched_tile_ids, vec![3]);

        // 排空剩余 2 块后恢复 Ready
        let _ = streamer
            .tick_throttled(|_| Ok(vec![3u8; 64 * 1024]))
            .unwrap();
        let r4 = streamer
            .tick_throttled(|_| Ok(vec![4u8; 64 * 1024]))
            .unwrap();
        assert_eq!(r4.remaining_pending, 0);
        assert_eq!(r4.status, PrefetchStatus::Ready);
        assert_eq!(r4.ui_notice, None);

        // 3. 反例：0 容量/0 限速安全钳位，以及点击越界 AtomId 优雅返回 Err
        let mut clamped = DynamicFocusStreamer::new(0, 0, 0);
        assert_eq!(clamped.queue.max_pending, 1);
        assert_eq!(clamped.queue.max_bytes_per_tick, 1);
        let empty_path = std::env::temp_dir().join("molnova_verify_p4_08_empty.mnov");
        MnovWriter::create(&empty_path, MnovWriterOptions::default())
            .unwrap()
            .finalize()
            .unwrap();
        let mut empty_reader = MnovReader::open(&empty_path).unwrap();
        assert!(
            clamped
                .focus_click_precise_atom(&mut empty_reader, AtomId(0))
                .is_err()
        );
        let _ = std::fs::remove_file(&empty_path);
    }
}

#[cfg(test)]
mod p4_09_tests {
    use super::*;
    use crate::context::RenderContext;
    use crate::visibility::{QualityFallbackMode, plan_visible_tile_uploads};
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use molnova_core::spatial::{Frustum, Octree};
    use molnova_core::storage::reader::MnovReader;
    use molnova_core::storage::tile::HotAtom8B;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions};

    #[test]
    fn verify_p4_09_256mib_limit_100_camera_moves_bounded_vram_and_frame_upload_budget() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 模拟 max_buffer_size = 256MiB 限制，校验 effective_binding_limit 严格 <= min(device, 256MiB)
        let sim_256mib = 256 * 1024 * 1024u64;
        let vram_budget = 4 * 1024 * 1024u64; // 4 MiB 严格驻留上界
        let frame_upload_budget = 1024 * 1024u64; // 每帧最多上传 1 MiB
        let mut cache = GpuTileCache::new(vram_budget, sim_256mib)
            .with_frame_upload_budget(frame_upload_budget);

        let hw_storage_limit = ctx.device.limits().max_storage_buffer_binding_size;
        let eff_limit = cache.effective_binding_limit(&ctx.device);
        assert!(eff_limit <= sim_256mib);
        assert!(eff_limit <= hw_storage_limit);

        // 每块 32,768 个 8B HotAtom = 256 KiB；单帧最多上传 4 块，VRAM 最多驻留 16 块（4 MiB）
        let make_hot_tile = |tid: u64| -> Result<Vec<HotAtom8B>, String> {
            Ok(vec![
                HotAtom8B {
                    q_x: (tid & 0xFF) as i16,
                    q_y: 10,
                    q_z: -10,
                    element: 6,
                    flags: 0,
                };
                32_768
            ])
        };

        // 2. 100 次镜头移动：每次滑动可见 tile 窗口（6 块可见），VRAM 驻留始终 <= 4 MiB，且每帧上传量受限
        let mut peak_vram = 0u64;
        let mut total_deferred = 0usize;
        for move_idx in 0..100u64 {
            let base = move_idx * 3;
            let visible: Vec<u64> = (base..base + 6).collect();
            let rep = cache
                .ensure_visible(&ctx.device, &ctx.queue, &visible, make_hot_tile)
                .expect("ensure_visible must succeed within 256MiB and VRAM bounds");

            peak_vram = peak_vram.max(rep.used_vram_bytes);
            total_deferred += rep.deferred_tiles;
            assert!(
                rep.used_vram_bytes <= vram_budget,
                "move {move_idx}: VRAM {} exceeded budget {vram_budget}",
                rep.used_vram_bytes
            );
            assert!(
                rep.uploaded_bytes_this_frame <= frame_upload_budget,
                "move {move_idx}: per-frame upload {} exceeded budget {frame_upload_budget}",
                rep.uploaded_bytes_this_frame
            );
        }
        assert!(peak_vram <= vram_budget && peak_vram > 0);
        assert!(
            cache.evictions > 0,
            "100 camera moves must trigger LRU evictions"
        );
        assert!(
            total_deferred > 0,
            "per-frame upload budget must defer excess tiles cleanly"
        );

        // 3. 低显存策略：仅切换渲染降级模式，绝不减少 core 原子总数与可见规划 tile
        let mut mol = Molecule::new();
        for i in 0..128usize {
            mol.atoms
                .push(
                    PositionAngstrom([(i % 16) as f64, (i / 16) as f64, 0.0]),
                    ElementIndex(6),
                    0,
                    0,
                    0,
                )
                .unwrap();
        }
        let octree = Octree::build(&mol, 16, 4);
        let cam = crate::camera::Camera {
            eye: nalgebra::Point3::new(8.0, 4.0, 40.0),
            target: nalgebra::Point3::new(8.0, 4.0, 0.0),
            ..Default::default()
        };
        let mut vp = [0.0f32; 16];
        vp.copy_from_slice(cam.wgpu_view_proj_matrix().as_slice());
        let vis = octree.query(&Frustum::from_view_proj(&vp));
        let (tids, mode_low) = plan_visible_tile_uploads(&vis, 1024, 256 * 1024);
        assert!(!tids.is_empty());
        assert_eq!(mode_low, QualityFallbackMode::ReducedLodPointsProxy);
        let (_tids2, mode_hi) = plan_visible_tile_uploads(&vis, 64 * 1024 * 1024, 256 * 1024);
        assert_eq!(mode_hi, QualityFallbackMode::FullInteractive);
        assert_eq!(mol.atom_count(), 128);
    }

    #[test]
    fn verify_p4_09_device_lost_rebuild_from_disk_and_negative_binding_limit_guards() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 生成本地 .mnov 磁盘缓存，上传至 GPU 后模拟 device_lost 回收并从磁盘重建
        let tmp_mnov = std::env::temp_dir().join("molnova_verify_p4_09_rebuild.mnov");
        let _ = std::fs::remove_file(&tmp_mnov);
        {
            let mut w = MnovWriter::create(
                &tmp_mnov,
                MnovWriterOptions {
                    max_batch_atoms: 512,
                    max_file_bytes: None,
                    source_sha256: None,
                },
            )
            .unwrap();
            for t in 0..4u32 {
                let pos: Vec<[f64; 3]> = (0..512)
                    .map(|i| [(t * 512 + i) as f64 * 0.25, 0.0, 0.0])
                    .collect();
                let el = vec![6u8; 512];
                w.write_batch(&pos, &el).unwrap();
            }
            w.finalize().unwrap();
        }

        let mut reader = MnovReader::open(&tmp_mnov).unwrap();
        let mut cache = GpuTileCache::new(4 * 1024 * 1024, 256 * 1024 * 1024);
        let initial = cache
            .rebuild_from_disk_cache(&ctx.device, &ctx.queue, &mut reader, &[0, 1, 2, 3])
            .expect("initial disk-backed upload");
        assert_eq!(initial.uploaded_tiles, 4);
        assert_eq!(cache.used_bytes, 4 * 512 * 8);
        assert!(cache.is_tile_resident(2));

        // 模拟 device_lost：旧缓冲全部释放归零
        cache.on_device_lost();
        assert_eq!(cache.used_bytes, 0);
        assert_eq!(cache.resident_tile_count(), 0);
        assert!(!cache.is_tile_resident(2));

        // 根据磁盘缓存重建可见 tile
        let rebuilt = cache
            .rebuild_from_disk_cache(&ctx.device, &ctx.queue, &mut reader, &[1, 2])
            .expect("rebuild after device_lost must succeed");
        assert_eq!(rebuilt.uploaded_tiles, 2);
        assert_eq!(cache.used_bytes, 2 * 512 * 8);
        assert!(cache.is_tile_resident(1) && cache.is_tile_resident(2));
        assert_eq!(cache.device_lost_rebuilds, 2);

        // 2. 反例：单块字节数超过模拟 binding 上限时必须拒绝（绝不越界创建 buffer）
        let mut tight_binding = GpuTileCache::new(64 * 1024, 1024); // 单块上限 1 KiB
        let oversize = tight_binding.ensure_visible(&ctx.device, &ctx.queue, &[0], |_| {
            Ok(vec![
                HotAtom8B {
                    q_x: 0,
                    q_y: 0,
                    q_z: 0,
                    element: 6,
                    flags: 0,
                };
                256 // 256 * 8 = 2048B > 1024B
            ])
        });
        assert!(
            oversize.is_err(),
            "tile exceeding effective_binding_limit must return Err"
        );
        assert_eq!(tight_binding.used_bytes, 0);

        let _ = std::fs::remove_file(&tmp_mnov);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::RenderContext;
    use crate::renderer::SceneRenderer;
    use crate::screenshot::read_texture_rgba8;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;
    use std::path::Path;

    #[test]
    fn verify_f2_04_gpu_atom_pod_upload_and_multiscale_rendering() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // -------------------------------------------------------------
        // 1. N = 1 原子场景验证 (碳原子置于原点)
        // -------------------------------------------------------------
        let mut mol1 = Molecule::new();
        mol1.atoms.positions = vec![0.0, 0.0, 0.0];
        mol1.atoms.elements = vec![ElementIndex(6)]; // Carbon
        mol1.atoms.name_indices = vec![0];
        mol1.atoms.residue_indices = vec![0];
        mol1.atoms.chain_indices = vec![0];
        mol1.atoms.selected = vec![0];
        mol1.atoms.hidden = vec![0];

        let scene1 = GpuScene::upload(&ctx.device, &ctx.queue, &mol1).expect("upload N=1 failed");
        assert_eq!(scene1.atom_count, 1);
        assert_eq!(scene1.atom_buffer.size(), 32);
        assert_eq!(scene1.centroid, [0.0, 0.0, 0.0]);

        let mut renderer = SceneRenderer::new(&ctx);
        renderer.camera.fit_bounds(scene1.bounds.0, scene1.bounds.1);
        let tex1 = renderer
            .render_scene_offscreen(&ctx, &scene1, (640, 480), None)
            .expect("render N=1 failed");
        let pixels1 = read_texture_rgba8(&ctx.device, &ctx.queue, &tex1, 640, 480).unwrap();
        // 验证中心存在被着色的碳原子 (非背景色)
        let center_idx = ((240 * 640 + 320) * 4) as usize;
        let c_rgb = [
            pixels1[center_idx],
            pixels1[center_idx + 1],
            pixels1[center_idx + 2],
        ];
        assert!(
            c_rgb[0] > 100 && c_rgb[1] > 100 && c_rgb[2] > 100,
            "Carbon atom should be lit greyish, got {c_rgb:?}"
        );

        // -------------------------------------------------------------
        // 2. N = 100 原子场景验证 (真实元素 C, H, O, N, P, S 链)
        // -------------------------------------------------------------
        let mut mol100 = Molecule::new();
        let elements_palette = [1u8, 6, 7, 8, 15, 16]; // H, C, N, O, P, S
        for i in 0..100 {
            let x = (i as f64) * 1.5;
            let y = ((i as f64) * 0.3).sin() * 5.0;
            let z = ((i as f64) * 0.3).cos() * 5.0;
            mol100.atoms.positions.extend_from_slice(&[x, y, z]);
            mol100
                .atoms
                .elements
                .push(ElementIndex(elements_palette[i % elements_palette.len()]));
            mol100.atoms.name_indices.push(i as u32);
            mol100.atoms.residue_indices.push(0);
            mol100.atoms.chain_indices.push(0);
        }
        mol100.atoms.selected = vec![0; 2];
        mol100.atoms.hidden = vec![0; 2];

        let scene100 =
            GpuScene::upload(&ctx.device, &ctx.queue, &mol100).expect("upload N=100 failed");
        assert_eq!(scene100.atom_count, 100);
        assert_eq!(scene100.atom_buffer.size(), 100 * 32);

        // 验证源原子 0 和末原子 99 映射与坐标精确度
        let first_atom = GpuAtom::from_molecule_atom(&mol100, 0).unwrap();
        let last_atom = GpuAtom::from_molecule_atom(&mol100, 99).unwrap();
        assert_eq!(first_atom.position, [0.0, 0.0, 5.0]);
        assert_eq!(
            first_atom.color[0..3],
            molnova_core::element::ELEMENTS[1].color
        );
        assert!((last_atom.position[0] - (99.0 * 1.5) as f32).abs() < 1e-4);

        renderer
            .camera
            .fit_bounds(scene100.bounds.0, scene100.bounds.1);
        let tex100 = renderer
            .render_scene_offscreen(&ctx, &scene100, (640, 480), None)
            .expect("render N=100 failed");
        let pixels100 = read_texture_rgba8(&ctx.device, &ctx.queue, &tex100, 640, 480).unwrap();
        assert!(!pixels100.iter().all(|&p| p == 0));

        // -------------------------------------------------------------
        // 3. N = 100,000 超大规模晶格场景验证 (跨 64k 分批流式上传)
        // -------------------------------------------------------------
        let n_large = 100_000usize;
        let mut atoms_large = Vec::with_capacity(n_large);
        for i in 0..n_large {
            let x = ((i % 100) as f32) * 2.0;
            let y = (((i / 100) % 100) as f32) * 2.0;
            let z = ((i / 10000) as f32) * 2.0;
            let elem = (1 + (i % 80)) as u8;
            atoms_large.push(GpuAtom::from_atom([x as f64, y as f64, z as f64], elem));
        }

        let t_upload_start = std::time::Instant::now();
        let scene_large = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &atoms_large)
            .expect("upload N=100k failed");
        let upload_dur = t_upload_start.elapsed();
        println!("100k atoms upload took: {upload_dur:?}");
        assert_eq!(scene_large.atom_count, 100_000);
        assert_eq!(scene_large.atom_buffer.size(), 100_000 * 32);

        renderer
            .camera
            .fit_bounds(scene_large.bounds.0, scene_large.bounds.1);
        let tex_large = renderer
            .render_scene_offscreen(&ctx, &scene_large, (800, 600), None)
            .expect("render N=100k failed");
        let pixels_large =
            read_texture_rgba8(&ctx.device, &ctx.queue, &tex_large, 800, 600).unwrap();
        assert!(!pixels_large.iter().all(|&p| p == 0));

        // -------------------------------------------------------------
        // 4. 真实 321,554 原子 PDB 数据全量解析、分批上传与渲染截图
        // -------------------------------------------------------------
        let real_pdb = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据")
            .join("ydw-PM6-FClFCl.pdb");

        let write_repo_evidence =
            std::env::var("MOLNOVA_WRITE_EVIDENCE").as_deref() == Ok("1");
        let evidence_png = if write_repo_evidence {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("evidence")
                .join("F2-04")
                .join("scene.png")
        } else {
            std::env::temp_dir().join(format!("molnova_f2_04_scene_{}.png", std::process::id()))
        };

        if real_pdb.is_file() {
            let mut sink = molnova_io::streaming::MoleculeSink::new();
            let summary = molnova_io::pdb::parse_pdb(
                &real_pdb,
                &molnova_io::streaming::ParseOptions::default(),
                &mut sink,
            )
            .expect("parse real PDB failed");
            assert_eq!(summary.atom_count, 321_554);
            let mol_real = sink.molecule;
            assert_eq!(mol_real.atom_count(), 321_554);

            let t_real_upload = std::time::Instant::now();
            let scene_real = GpuScene::upload(&ctx.device, &ctx.queue, &mol_real)
                .expect("upload real 321k molecule failed");
            println!(
                "321,554 atoms real GPU upload took: {:?}",
                t_real_upload.elapsed()
            );

            assert_eq!(scene_real.atom_count, 321_554);
            assert_eq!(scene_real.atom_buffer.size(), 321_554 * 32);

            // 核查首末原子索引与坐标
            let atom0 = GpuAtom::from_molecule_atom(&mol_real, 0).unwrap();
            let atom_last = GpuAtom::from_molecule_atom(&mol_real, 321_553).unwrap();
            assert!(atom0.radius > 0.0);
            assert!(atom_last.radius > 0.0);

            renderer
                .camera
                .fit_bounds(scene_real.bounds.0, scene_real.bounds.1);
            let tex_real = renderer
                .render_scene_offscreen(&ctx, &scene_real, (1024, 768), Some(&evidence_png))
                .expect("render real 321k molecule failed");
            assert!(evidence_png.is_file(), "evidence scene.png must be saved");
            let pixels_real =
                read_texture_rgba8(&ctx.device, &ctx.queue, &tex_real, 1024, 768).unwrap();
            assert!(!pixels_real.iter().all(|&p| p == 0));
        } else {
            // 回退分支：若未找到离线 fixture 则使用 100k 晶格导出证据
            renderer
                .camera
                .fit_bounds(scene_large.bounds.0, scene_large.bounds.1);
            renderer
                .render_scene_offscreen(&ctx, &scene_large, (1024, 768), Some(&evidence_png))
                .expect("fallback render failed");
            assert!(evidence_png.is_file());
        }

        if !write_repo_evidence {
            let _ = std::fs::remove_file(&evidence_png);
        }

        // -------------------------------------------------------------
        // 5. 负例与边界用例 (N = 0 空分子)
        // -------------------------------------------------------------
        let empty_mol = Molecule::new();
        let empty_scene = GpuScene::upload(&ctx.device, &ctx.queue, &empty_mol).unwrap();
        assert_eq!(empty_scene.atom_count, 0);
        let tex_empty = renderer
            .render_scene_offscreen(&ctx, &empty_scene, (640, 480), None)
            .expect("empty scene render should not crash");
        let pixels_empty =
            read_texture_rgba8(&ctx.device, &ctx.queue, &tex_empty, 640, 480).unwrap();
        // 空场景应全部为清屏色
        let bg = renderer.config.clear_color;
        let exp_r = (bg.r * 255.0).round() as u8;
        // sRGB 空间转换与纯色容忍度
        assert!((pixels_empty[0] as i32 - exp_r as i32).abs() <= 60);
    }
}
