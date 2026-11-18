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
}
