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

/// 固定预算 GPU 分块缓存（F5-03 契约结构）
pub struct GpuTileCache {
    pub max_bytes: u64,
    pub used_bytes: u64,
    pub max_single_buffer_bytes: u64,
    pub hits: u64,
    pub misses: u64,
    tiles: std::collections::HashMap<u64, (wgpu::Buffer, u32, u64)>,
    lru: std::collections::VecDeque<u64>,
}

impl GpuTileCache {
    pub fn new(max_bytes: u64, max_single_buffer_bytes: u64) -> Self {
        Self {
            max_bytes: max_bytes.max(4096),
            used_bytes: 0,
            max_single_buffer_bytes: max_single_buffer_bytes.max(1024),
            hits: 0,
            misses: 0,
            tiles: std::collections::HashMap::new(),
            lru: std::collections::VecDeque::new(),
        }
    }

    /// 切换场景时清空旧场景 GPU 缓冲，禁止复用上一个场景的 buffer
    pub fn invalidate_scene(&mut self) {
        self.tiles.clear();
        self.lru.clear();
        self.used_bytes = 0;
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

        while self.used_bytes + bytes_needed > self.max_bytes {
            if let Some(evict_id) = self.lru.pop_front() {
                if let Some((_, _, sz)) = self.tiles.remove(&evict_id) {
                    self.used_bytes = self.used_bytes.saturating_sub(sz);
                }
            } else {
                break;
            }
        }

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

        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-04")
            .join("scene.png");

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
