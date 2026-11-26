//! Trajectory — 轨迹抽象接口、帧元数据与 LRU 帧缓存系统
//!
//! 满足 F6-01 规范契约：
//! - `Trajectory::frame`
//! - `TrajectoryCache::seek`
//! - 支持流式分帧读取、随机访问 seek、LRU 缓存管理、播放/暂停/循环与速率控制

use molnova_core::molecule::UnitCell;
use molnova_core::sha256::Sha256;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use thiserror::Error;

/// 轨迹解析与运行时错误
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TrajectoryError {
    #[error("invalid magic number: expected 1995, got {0}")]
    InvalidMagic(i32),

    #[error("atom count mismatch at frame {frame}: expected {expected}, got {got}")]
    AtomCountMismatch {
        expected: usize,
        got: usize,
        frame: usize,
    },

    #[error("frame index out of bounds: index {index}, total frames {total}")]
    FrameOutOfBounds { index: usize, total: usize },

    #[error("unexpected end of file / truncated trajectory stream")]
    UnexpectedEof,

    #[error("truncated file: expected at least {expected_bytes} bytes, got {actual_bytes}")]
    TruncatedFile {
        expected_bytes: usize,
        actual_bytes: usize,
    },

    #[error("malformed trajectory data: {0}")]
    MalformedData(String),

    #[error("I/O error: {0}")]
    Io(String),
}

/// 轨迹单帧（单位全部规约至 Å 与皮秒 ps）
#[derive(Debug, Clone, PartialEq)]
pub struct TrajectoryFrame {
    /// 积分时间步
    pub step: i32,
    /// 模拟时间（皮秒，ps）
    pub time_ps: f64,
    /// 原子坐标列表（单位 Å，长度等于原子数）
    pub positions: Vec<[f32; 3]>,
    /// 周期性盒 / 晶胞
    pub cell: Option<UnitCell>,
    /// 坐标 SHA-256 哈希值
    pub xyz_hash: [u8; 32],
}

impl TrajectoryFrame {
    /// 构造新轨迹帧，并自动计算坐标 SHA-256 哈希
    pub fn new(step: i32, time_ps: f64, positions: Vec<[f32; 3]>, cell: Option<UnitCell>) -> Self {
        let xyz_hash = Self::calculate_xyz_hash(&positions);
        Self {
            step,
            time_ps,
            positions,
            cell,
            xyz_hash,
        }
    }

    /// 按照毫埃 (milli-Angstrom) 整数计算确定性的坐标 SHA-256
    pub fn calculate_xyz_hash(positions: &[[f32; 3]]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        for pos in positions {
            let x = (pos[0] as f64 * 1000.0).round() as i64;
            let y = (pos[1] as f64 * 1000.0).round() as i64;
            let z = (pos[2] as f64 * 1000.0).round() as i64;
            hasher.update(&x.to_le_bytes());
            hasher.update(&y.to_le_bytes());
            hasher.update(&z.to_le_bytes());
        }
        hasher.finalize()
    }

    /// 返回坐标 SHA-256 字符串（十六进制）
    pub fn compute_xyz_hash(&self) -> String {
        self.xyz_hash
            .iter()
            .fold(String::with_capacity(64), |mut acc, b| {
                use std::fmt::Write;
                let _ = write!(acc, "{b:02x}");
                acc
            })
    }
}

/// 轨迹源统一契约接口
pub trait Trajectory: Send {
    /// 轨迹总帧数
    fn frame_count(&self) -> usize;

    /// 轨迹系统原子数
    fn atom_count(&self) -> usize;

    /// 读取并返回指定索引的轨迹帧（F6-01 契约函数）
    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError>;

    /// 轨迹标题或注释
    fn title(&self) -> &str {
        ""
    }
}

/// 轨迹帧 LRU 缓存系统与时间轴控制器（F6-01 契约结构）
pub struct TrajectoryCache {
    source: Box<dyn Trajectory>,
    capacity: usize,
    cache: HashMap<usize, Arc<TrajectoryFrame>>,
    access_order: VecDeque<usize>,
    current_index: usize,
    current_frame: Option<Arc<TrajectoryFrame>>,
    is_playing: bool,
    playback_speed: f32,
    loop_playback: bool,
    accumulated_time: f64,
    cache_hits: usize,
    cache_misses: usize,
}

impl TrajectoryCache {
    /// 创建具有指定 LRU 容量的轨迹缓存
    pub fn new(mut source: Box<dyn Trajectory>, capacity: usize) -> Self {
        let cap = capacity.max(2);
        let mut cache = HashMap::new();
        let mut access_order = VecDeque::new();
        let current_frame = if source.frame_count() > 0 {
            if let Ok(f) = source.frame(0) {
                let arc = Arc::new(f);
                cache.insert(0, Arc::clone(&arc));
                access_order.push_back(0);
                Some(arc)
            } else {
                None
            }
        } else {
            None
        };

        Self {
            source,
            capacity: cap,
            cache,
            access_order,
            current_index: 0,
            current_frame,
            is_playing: false,
            playback_speed: 1.0,
            loop_playback: true,
            accumulated_time: 0.0,
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    /// 随机跳转到指定帧（F6-01 契约函数），LRU 命中直接返回，未命中从底层流式读取
    pub fn seek(&mut self, frame_idx: usize) -> Result<Arc<TrajectoryFrame>, TrajectoryError> {
        let total = self.source.frame_count();
        if frame_idx >= total {
            return Err(TrajectoryError::FrameOutOfBounds {
                index: frame_idx,
                total,
            });
        }

        if let Some(frame) = self.cache.get(&frame_idx) {
            self.cache_hits += 1;
            let frame_arc = Arc::clone(frame);
            self.access_order.retain(|&idx| idx != frame_idx);
            self.access_order.push_back(frame_idx);
            self.current_index = frame_idx;
            self.current_frame = Some(Arc::clone(&frame_arc));
            return Ok(frame_arc);
        }

        self.cache_misses += 1;
        let raw_frame = self.source.frame(frame_idx)?;
        let frame_arc = Arc::new(raw_frame);

        if self.cache.len() >= self.capacity
            && let Some(oldest) = self.access_order.pop_front()
        {
            self.cache.remove(&oldest);
        }

        self.cache.insert(frame_idx, Arc::clone(&frame_arc));
        self.access_order.push_back(frame_idx);
        self.current_index = frame_idx;
        self.current_frame = Some(Arc::clone(&frame_arc));

        Ok(frame_arc)
    }

    /// 当前激活的帧
    pub fn current_frame(&self) -> Option<Arc<TrajectoryFrame>> {
        self.current_frame.as_ref().map(Arc::clone)
    }

    /// 当前激活帧索引
    pub fn current_index(&self) -> usize {
        self.current_index
    }

    /// 轨迹总帧数
    pub fn frame_count(&self) -> usize {
        self.source.frame_count()
    }

    /// 系统原子数
    pub fn atom_count(&self) -> usize {
        self.source.atom_count()
    }

    /// 是否处于自动播放状态
    pub fn is_playing(&self) -> bool {
        self.is_playing
    }

    /// 开始播放
    pub fn play(&mut self) {
        self.is_playing = true;
    }

    /// 暂停播放
    pub fn pause(&mut self) {
        self.is_playing = false;
    }

    /// 切换播放/暂停
    pub fn toggle_play(&mut self) {
        self.is_playing = !self.is_playing;
    }

    /// 设置循环播放模式
    pub fn set_loop(&mut self, loop_playback: bool) {
        self.loop_playback = loop_playback;
    }

    /// 是否循环播放
    pub fn is_loop(&self) -> bool {
        self.loop_playback
    }

    /// 设置播放倍速 (0.25x - 4.0x)
    pub fn set_speed(&mut self, speed: f32) {
        self.playback_speed = speed.clamp(0.25, 4.0);
    }

    /// 获取播放倍速
    pub fn speed(&self) -> f32 {
        self.playback_speed
    }

    /// 单步步进至下一帧
    pub fn step_forward(&mut self) -> Result<Arc<TrajectoryFrame>, TrajectoryError> {
        let total = self.frame_count();
        if total == 0 {
            return Err(TrajectoryError::FrameOutOfBounds { index: 0, total: 0 });
        }
        let next_idx = if self.current_index + 1 < total {
            self.current_index + 1
        } else if self.loop_playback {
            0
        } else {
            self.current_index
        };
        self.seek(next_idx)
    }

    /// 单步回退至上一帧
    pub fn step_backward(&mut self) -> Result<Arc<TrajectoryFrame>, TrajectoryError> {
        let total = self.frame_count();
        if total == 0 {
            return Err(TrajectoryError::FrameOutOfBounds { index: 0, total: 0 });
        }
        let prev_idx = if self.current_index > 0 {
            self.current_index - 1
        } else if self.loop_playback {
            total - 1
        } else {
            0
        };
        self.seek(prev_idx)
    }

    /// 每一渲染帧调用：若处于播放状态则按时间步长推进并返回更新后的帧
    pub fn update(
        &mut self,
        dt_seconds: f64,
    ) -> Option<Result<Arc<TrajectoryFrame>, TrajectoryError>> {
        if !self.is_playing || self.frame_count() <= 1 {
            return None;
        }

        self.accumulated_time += dt_seconds * self.playback_speed as f64;
        let frame_duration = 0.05; // 基础 20 fps 播放频率

        if self.accumulated_time >= frame_duration {
            self.accumulated_time %= frame_duration;
            Some(self.step_forward())
        } else {
            None
        }
    }

    /// 缓存命中数
    pub fn cache_hits(&self) -> usize {
        self.cache_hits
    }

    /// 缓存未命中数
    pub fn cache_misses(&self) -> usize {
        self.cache_misses
    }

    /// 当前驻留缓存的帧数量（验证有界缓存绝不全帧常驻）
    pub fn cached_frame_count(&self) -> usize {
        self.cache.len()
    }

    /// 预取窗口内有界预取（仅加载 `center+1 ..= center+radius`，受 `self.capacity` 严格封顶）
    pub fn prefetch_window(&mut self, center_frame: usize, radius: usize) -> usize {
        let total = self.source.frame_count();
        if total == 0 || radius == 0 {
            return 0;
        }
        let max_prefetch = radius.min(self.capacity.saturating_sub(1));
        let mut prefetched = 0usize;
        for delta in 1..=max_prefetch {
            let target = center_frame + delta;
            if target >= total {
                break;
            }
            if self.cache.contains_key(&target) {
                continue;
            }
            if let Ok(raw) = self.source.frame(target) {
                let arc = Arc::new(raw);
                if self.cache.len() >= self.capacity
                    && let Some(oldest) = self.access_order.pop_front()
                {
                    self.cache.remove(&oldest);
                }
                self.cache.insert(target, arc);
                self.access_order.push_back(target);
                prefetched += 1;
            }
        }
        prefetched
    }
}

/// P5-01 固定拓扑原子数强校验包装器，实现 `molnova_core::trajectory::TrajectoryReader`
pub struct TopologyCheckedTrajectoryReader<T: Trajectory> {
    inner: T,
    expected_topology_atoms: usize,
}

impl<T: Trajectory> TopologyCheckedTrajectoryReader<T> {
    pub fn new(inner: T, expected_topology_atoms: usize) -> Result<Self, TrajectoryError> {
        if inner.atom_count() != expected_topology_atoms {
            return Err(TrajectoryError::AtomCountMismatch {
                expected: expected_topology_atoms,
                got: inner.atom_count(),
                frame: 0,
            });
        }
        Ok(Self {
            inner,
            expected_topology_atoms,
        })
    }
}

impl<T: Trajectory> molnova_core::trajectory::TrajectoryReader
    for TopologyCheckedTrajectoryReader<T>
{
    fn frame_count(&self) -> usize {
        self.inner.frame_count()
    }

    fn topology_atom_count(&self) -> usize {
        self.expected_topology_atoms
    }

    fn read_frame(
        &mut self,
        index: usize,
    ) -> molnova_core::Result<molnova_core::trajectory::Frame> {
        let f = self
            .inner
            .frame(index)
            .map_err(|e| molnova_core::CoreError::Validation(e.to_string()))?;
        if f.positions.len() != self.expected_topology_atoms {
            return Err(molnova_core::CoreError::Validation(format!(
                "atom count mismatch at frame {index}: expected {}, got {}",
                self.expected_topology_atoms,
                f.positions.len()
            )));
        }
        Ok(molnova_core::trajectory::Frame {
            index,
            step: f.step,
            time: f.time_ps,
            positions: f.positions,
            cell: f.cell,
        })
    }
}

/// P5-01 帧双缓冲控制器（Front 正在渲染，Back 预取/上传下一帧，无锁切换且不丢当前视图）
#[derive(Debug, Default)]
pub struct FrameDoubleBuffer {
    front: Option<Arc<TrajectoryFrame>>,
    back: Option<Arc<TrajectoryFrame>>,
    front_index: Option<usize>,
    back_index: Option<usize>,
}

impl FrameDoubleBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stage_back(&mut self, index: usize, frame: Arc<TrajectoryFrame>) {
        self.back_index = Some(index);
        self.back = Some(frame);
    }

    pub fn swap(&mut self) -> Option<(usize, Arc<TrajectoryFrame>)> {
        if let (Some(idx), Some(frame)) = (self.back_index.take(), self.back.take()) {
            self.front_index = Some(idx);
            self.front = Some(Arc::clone(&frame));
            Some((idx, frame))
        } else {
            None
        }
    }

    pub fn front(&self) -> Option<(usize, Arc<TrajectoryFrame>)> {
        Some((self.front_index?, Arc::clone(self.front.as_ref()?)))
    }
}

#[cfg(test)]
mod p5_01_tests {
    use super::*;
    use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use molnova_core::trajectory::{
        Frame, FrameOffsetIndex, TrajectoryReader, apply_frame_positions_preserve_topology,
    };

    struct SyntheticTrajectory {
        frames: Vec<TrajectoryFrame>,
        atoms: usize,
    }

    impl SyntheticTrajectory {
        fn build(frame_count: usize, atom_count: usize) -> Self {
            let mut frames = Vec::with_capacity(frame_count);
            for f in 0..frame_count {
                let mut pos = Vec::with_capacity(atom_count);
                for a in 0..atom_count {
                    pos.push([
                        a as f32 + f as f32 * 0.1,
                        (f as f32) * 0.5,
                        -(a as f32) * 0.25,
                    ]);
                }
                frames.push(TrajectoryFrame::new(
                    f as i32 * 10,
                    f as f64 * 2.0,
                    pos,
                    UnitCell::from_gro_box_nm(&[5.0, 5.0, 5.0]),
                ));
            }
            Self {
                frames,
                atoms: atom_count,
            }
        }
    }

    impl Trajectory for SyntheticTrajectory {
        fn frame_count(&self) -> usize {
            self.frames.len()
        }

        fn atom_count(&self) -> usize {
            self.atoms
        }

        fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
            self.frames
                .get(index)
                .cloned()
                .ok_or(TrajectoryError::FrameOutOfBounds {
                    index,
                    total: self.frames.len(),
                })
        }
    }

    #[test]
    fn verify_p5_01_0_1_100_frames_random_seek_double_buffer_and_disk_index() {
        // 1. 边界：0 帧轨迹与 1 帧轨迹
        let mut r0 = TopologyCheckedTrajectoryReader::new(SyntheticTrajectory::build(0, 8), 8)
            .expect("0-frame reader");
        assert_eq!(r0.frame_count(), 0);
        assert!(r0.read_frame(0).is_err());

        let mut r1 = TopologyCheckedTrajectoryReader::new(SyntheticTrajectory::build(1, 8), 8)
            .expect("1-frame reader");
        assert_eq!(r1.frame_count(), 1);
        let f0 = r1.read_frame(0).unwrap();
        assert_eq!(f0.positions.len(), 8);
        assert_eq!(f0.time, 0.0);
        assert!(r1.read_frame(1).is_err());

        // 2. 正例：100 帧随机访问、双缓冲切换与有界预取（绝不全帧常驻内存）
        let mut cache = TrajectoryCache::new(Box::new(SyntheticTrajectory::build(100, 16)), 6);
        let mut dbl = FrameDoubleBuffer::new();

        let probe_order = [99usize, 0, 50, 17, 83, 0, 99, 42, 1, 75, 50];
        for &idx in &probe_order {
            let f = cache.seek(idx).expect("random frame seek");
            assert_eq!(f.positions.len(), 16);
            assert!((f.time_ps - (idx as f64 * 2.0)).abs() < 1e-9);
            assert!((f.positions[3][0] - (3.0 + idx as f32 * 0.1)).abs() < 1e-5);
            let _ = cache.prefetch_window(idx, 2);
            assert!(
                cache.cached_frame_count() <= 6,
                "bounded trajectory cache exceeded cap 6: {}",
                cache.cached_frame_count()
            );
            dbl.stage_back(idx, Arc::clone(&f));
            let (swapped_idx, front) = dbl.swap().unwrap();
            assert_eq!(swapped_idx, idx);
            assert_eq!(front.xyz_hash, f.xyz_hash);
        }
        assert!(cache.cache_hits() >= 2);

        // 3. 时间轴映射与磁盘偏移索引落盘往返
        let mut index = FrameOffsetIndex::new(16, 102_400);
        for i in 0..100usize {
            index.push((i as u64) * 1024, 1024, i as f64 * 2.0);
        }
        assert_eq!(index.time_ps_for_frame(25), Some(50.0));
        assert_eq!(index.frame_for_time_ps(50.0), Some(25));
        assert_eq!(index.frame_for_time_ps(50.4), Some(25));
        assert_eq!(index.frame_for_time_ps(51.6), Some(26));

        let idx_path = std::env::temp_dir().join("molnova_verify_p5_01.tidx");
        let _ = std::fs::remove_file(&idx_path);
        index.save_to_disk(&idx_path).unwrap();
        let loaded = FrameOffsetIndex::load_from_disk(&idx_path).unwrap();
        assert_eq!(loaded, index);
        let _ = std::fs::remove_file(&idx_path);
    }

    #[test]
    fn verify_p5_01_topology_mismatch_rejected_and_atom_id_residue_preserved() {
        // 1. 反例：轨迹原子数与固定 topology 不匹配必须报明确错误
        let err = TopologyCheckedTrajectoryReader::new(SyntheticTrajectory::build(5, 12), 10)
            .err()
            .expect("mismatch must error");
        assert!(matches!(
            err,
            TrajectoryError::AtomCountMismatch {
                expected: 10,
                got: 12,
                ..
            }
        ));

        // 2. 应用帧位置绝不改变稳定 AtomId、元素、残基/链定义或选择状态
        let mut mol = Molecule::new();
        for i in 0..4usize {
            let id = mol
                .atoms
                .push(
                    PositionAngstrom([0.0, 0.0, 0.0]),
                    ElementIndex((i + 6) as u8),
                    i as u32,
                    10 + i as i32,
                    1,
                )
                .unwrap();
            assert_eq!(id, AtomId(i as u32));
        }
        mol.atoms.set_selected(AtomId(2), true).unwrap();

        let good_frame = Frame {
            index: 3,
            step: 30,
            time: 6.0,
            positions: vec![
                [1.0, 2.0, 3.0],
                [4.0, 5.0, 6.0],
                [7.0, 8.0, 9.0],
                [10.0, 11.0, 12.0],
            ],
            cell: UnitCell::from_gro_box_nm(&[4.0, 4.0, 4.0]),
        };
        apply_frame_positions_preserve_topology(&mut mol, &good_frame).unwrap();
        assert_eq!(
            mol.atoms.get(AtomId(2)).unwrap().position.0,
            [7.0, 8.0, 9.0]
        );
        assert_eq!(mol.atoms.get(AtomId(2)).unwrap().element, ElementIndex(8));
        assert_eq!(mol.atoms.get(AtomId(2)).unwrap().residue_index, 12);
        assert!(mol.atoms.is_selected(AtomId(2)).unwrap());

        // 真实 GPU 渲染轨迹帧截图（960x540）用于 P5-01 视觉验收证据
        if let Ok(ctx) = molnova_render::context::RenderContext::probe_headless() {
            let scene = molnova_render::upload::GpuScene::upload(&ctx.device, &ctx.queue, &mol)
                .expect("upload trajectory frame to GPU");
            let mut renderer = molnova_render::renderer::SceneRenderer::new(&ctx);
            renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
            let out_png = std::env::temp_dir().join("molnova_p5_01_scene.png");
            let _ = renderer
                .render_scene_offscreen(&ctx, &scene, (960, 540), Some(&out_png))
                .expect("render trajectory frame offscreen PNG");
            assert!(out_png.is_file());
        }

        // 反例：帧原子数不匹配或含 NaN 坐标必须拒绝且不破坏已有坐标
        let bad_len_frame = Frame {
            index: 4,
            step: 40,
            time: 8.0,
            positions: vec![[0.0, 0.0, 0.0]; 3],
            cell: None,
        };
        assert!(apply_frame_positions_preserve_topology(&mut mol, &bad_len_frame).is_err());

        let nan_frame = Frame {
            index: 5,
            step: 50,
            time: 10.0,
            positions: vec![
                [1.0, 1.0, 1.0],
                [f32::NAN, 0.0, 0.0],
                [2.0, 2.0, 2.0],
                [3.0, 3.0, 3.0],
            ],
            cell: None,
        };
        assert!(apply_frame_positions_preserve_topology(&mut mol, &nan_frame).is_err());
        assert_eq!(
            mol.atoms.get(AtomId(2)).unwrap().position.0,
            [7.0, 8.0, 9.0]
        );

        // 反例：损坏/截断磁盘索引文件必须拒绝
        let bad_idx = std::env::temp_dir().join("molnova_verify_p5_01_bad.tidx");
        std::fs::write(&bad_idx, b"BADMAGIC1234").unwrap();
        assert!(FrameOffsetIndex::load_from_disk(&bad_idx).is_err());
        let _ = std::fs::remove_file(&bad_idx);
    }
}
