//! Trajectory — 核心轨迹帧数据结构、统一读取契约与持久化帧偏移索引 (P5-01)
//!
//! 满足 P5-01 规范契约：
//! - `Frame { positions, time, cell }`
//! - `TrajectoryReader::frame_count` / `read_frame(index)`（固定 topology 原子数强校验）
//! - `FrameOffsetIndex`（时间轴 ↔ 帧编号映射 + 流式扫描后磁盘持久化，严禁全帧常驻内存）
//! - `apply_frame_positions_preserve_topology`（更新坐标绝不改变稳定 `AtomId` 与残基定义）

use crate::error::{CoreError, Result};
use crate::molecule::{Molecule, UnitCell};
use std::path::Path;

/// 磁盘持久化帧偏移索引文件魔数
pub const TRAJ_INDEX_MAGIC: [u8; 8] = *b"MNOVTIDX";

/// P5-01 契约单帧数据结构（位置单位 Å，时间单位 ps）
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub index: usize,
    pub step: i32,
    /// 模拟时间（ps）
    pub time: f64,
    /// 原子坐标（Å，长度必须严格等于固定 topology 原子数）
    pub positions: Vec<[f32; 3]>,
    /// 周期性晶胞（可选）
    pub cell: Option<UnitCell>,
}

/// P5-01 核心轨迹读取统一接口
pub trait TrajectoryReader: Send {
    /// 轨迹总帧数
    fn frame_count(&self) -> usize;

    /// 绑定的固定拓扑原子数
    fn topology_atom_count(&self) -> usize;

    /// 读取指定编号的帧，必须校验原子数与固定 topology 一致
    fn read_frame(&mut self, index: usize) -> Result<Frame>;
}

/// 单帧文件偏移与时间轴索引条目
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameIndexEntry {
    pub frame_index: usize,
    pub byte_offset: u64,
    pub byte_len: u64,
    pub time_ps: f64,
}

/// 轨迹文件偏移与时间轴映射索引（支持流式扫描构建并原子落盘，绝不全帧常驻内存）
#[derive(Debug, Clone, PartialEq)]
pub struct FrameOffsetIndex {
    pub topology_atom_count: usize,
    pub source_size_bytes: u64,
    pub entries: Vec<FrameIndexEntry>,
}

impl FrameOffsetIndex {
    pub fn new(topology_atom_count: usize, source_size_bytes: u64) -> Self {
        Self {
            topology_atom_count,
            source_size_bytes,
            entries: Vec::new(),
        }
    }

    pub fn push(&mut self, byte_offset: u64, byte_len: u64, time_ps: f64) {
        let frame_index = self.entries.len();
        self.entries.push(FrameIndexEntry {
            frame_index,
            byte_offset,
            byte_len,
            time_ps,
        });
    }

    pub fn frame_count(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 帧编号 -> 模拟时间（ps）
    pub fn time_ps_for_frame(&self, index: usize) -> Option<f64> {
        self.entries.get(index).map(|e| e.time_ps)
    }

    /// 时间轴（ps）-> 最近帧编号（单调时间轴下 O(log F) 二分查找，兼容非单调退化扫描）
    pub fn frame_for_time_ps(&self, time_ps: f64) -> Option<usize> {
        if self.entries.is_empty() || !time_ps.is_finite() {
            return None;
        }
        let is_monotonic = self
            .entries
            .windows(2)
            .all(|w| w[0].time_ps <= w[1].time_ps);
        if is_monotonic {
            let pos = self.entries.partition_point(|e| e.time_ps < time_ps);
            if pos == 0 {
                return Some(0);
            }
            if pos >= self.entries.len() {
                return Some(self.entries.len() - 1);
            }
            let d_prev = (time_ps - self.entries[pos - 1].time_ps).abs();
            let d_curr = (self.entries[pos].time_ps - time_ps).abs();
            Some(if d_prev <= d_curr { pos - 1 } else { pos })
        } else {
            self.entries
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (a.time_ps - time_ps)
                        .abs()
                        .total_cmp(&(b.time_ps - time_ps).abs())
                })
                .map(|(idx, _)| idx)
        }
    }

    /// 原子落盘二进制小端帧偏移索引（temp + rename）
    pub fn save_to_disk(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| CoreError::Validation(format!("create index dir failed: {e}")))?;
        }
        let mut buf = Vec::with_capacity(32 + self.entries.len() * 24);
        buf.extend_from_slice(&TRAJ_INDEX_MAGIC);
        buf.extend_from_slice(&(self.topology_atom_count as u64).to_le_bytes());
        buf.extend_from_slice(&self.source_size_bytes.to_le_bytes());
        buf.extend_from_slice(&(self.entries.len() as u64).to_le_bytes());
        for e in &self.entries {
            buf.extend_from_slice(&e.byte_offset.to_le_bytes());
            buf.extend_from_slice(&e.byte_len.to_le_bytes());
            buf.extend_from_slice(&e.time_ps.to_le_bytes());
        }
        let tmp = path.with_extension("tidx.tmp");
        std::fs::write(&tmp, &buf)
            .map_err(|e| CoreError::Validation(format!("write temp index failed: {e}")))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| CoreError::Validation(format!("atomic rename index failed: {e}")))?;
        Ok(())
    }

    /// 从磁盘读取帧偏移索引（严格边界与魔数校验）
    pub fn load_from_disk(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)
            .map_err(|e| CoreError::Validation(format!("read index failed: {e}")))?;
        if bytes.len() < 32 {
            return Err(CoreError::Validation(format!(
                "truncated trajectory index: {} < 32 bytes",
                bytes.len()
            )));
        }
        if bytes[0..8] != TRAJ_INDEX_MAGIC {
            return Err(CoreError::Validation(
                "invalid trajectory index magic".to_string(),
            ));
        }
        let topology_atom_count = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]) as usize;
        let source_size_bytes = u64::from_le_bytes([
            bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
        ]);
        let count = u64::from_le_bytes([
            bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30], bytes[31],
        ]) as usize;
        let expected_len = 32usize
            .checked_add(count.checked_mul(24).ok_or_else(|| {
                CoreError::Validation("trajectory index count overflow".to_string())
            })?)
            .ok_or_else(|| CoreError::Validation("trajectory index size overflow".to_string()))?;
        if bytes.len() < expected_len {
            return Err(CoreError::Validation(format!(
                "truncated trajectory index entries: expected {expected_len}, got {}",
                bytes.len()
            )));
        }

        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let off = 32 + i * 24;
            let byte_offset = u64::from_le_bytes([
                bytes[off],
                bytes[off + 1],
                bytes[off + 2],
                bytes[off + 3],
                bytes[off + 4],
                bytes[off + 5],
                bytes[off + 6],
                bytes[off + 7],
            ]);
            let byte_len = u64::from_le_bytes([
                bytes[off + 8],
                bytes[off + 9],
                bytes[off + 10],
                bytes[off + 11],
                bytes[off + 12],
                bytes[off + 13],
                bytes[off + 14],
                bytes[off + 15],
            ]);
            let time_ps = f64::from_le_bytes([
                bytes[off + 16],
                bytes[off + 17],
                bytes[off + 18],
                bytes[off + 19],
                bytes[off + 20],
                bytes[off + 21],
                bytes[off + 22],
                bytes[off + 23],
            ]);
            entries.push(FrameIndexEntry {
                frame_index: i,
                byte_offset,
                byte_len,
                time_ps,
            });
        }
        Ok(Self {
            topology_atom_count,
            source_size_bytes,
            entries,
        })
    }
}

/// 将轨迹帧坐标应用到固定拓扑 `Molecule`：
/// 仅更新 `positions` 与 `unit_cell`，严禁改变稳定 `AtomId`、元素、残基/链定义或选择状态
pub fn apply_frame_positions_preserve_topology(mol: &mut Molecule, frame: &Frame) -> Result<()> {
    let expected = mol.atoms.len();
    let got = frame.positions.len();
    if got != expected {
        return Err(CoreError::Validation(format!(
            "topology atom count mismatch at frame {}: expected {expected}, got {got}",
            frame.index
        )));
    }
    for (i, pos) in frame.positions.iter().enumerate() {
        if !pos[0].is_finite() || !pos[1].is_finite() || !pos[2].is_finite() {
            return Err(CoreError::Validation(format!(
                "non-finite trajectory coordinate at frame {} atom {i}: {pos:?}",
                frame.index
            )));
        }
    }
    for (i, pos) in frame.positions.iter().enumerate() {
        let p = i * 3;
        mol.atoms.positions[p] = pos[0] as f64;
        mol.atoms.positions[p + 1] = pos[1] as f64;
        mol.atoms.positions[p + 2] = pos[2] as f64;
    }
    if frame.cell.is_some() {
        mol.cell = frame.cell;
    }
    Ok(())
}
