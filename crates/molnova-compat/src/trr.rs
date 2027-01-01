//! GROMACS TRR Full-Precision Trajectory Parser & Indexed Random-Access Reader (F7-02 / P6-05)
//!
//! 支持 GROMACS TRR (XDR Big-Endian) 全精度轨迹流与文件级偏移索引随机访问：
//! - 完整解析标准 GROMACS/MDAnalysis TRR 头部（Magic 1993、XDR `slen + xdr_string` 版本串、块长度校验）
//! - 自动处理单精度 (float32) 与双精度 (float64) 浮点数，单位规约至 Å (nm -> Å, x10)
//! - 保留完整 3×3（含非正交/三斜）晶胞矩阵、步数 (`step`) 与时间 (`time_ps`)
//! - 提供 [`IndexedTrrReader`] O(1) 随机帧寻址与拓扑原子数一致性校验

use crate::error::CompatError;
use crate::vasp::unit_cell_from_lattice_angstrom;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

const TRR_MAGIC: i32 = 1993;

/// 内存态 TRR 轨迹（兼容 F7-02 `read_trr` 契约）
#[derive(Debug)]
pub struct TrrTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
    frame_offsets: Vec<u64>,
}

impl TrrTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
            frame_offsets: Vec::new(),
        }
    }

    pub fn with_offsets(
        frames: Vec<TrajectoryFrame>,
        atom_count: usize,
        title: String,
        frame_offsets: Vec<u64>,
    ) -> Self {
        Self {
            frames,
            atom_count,
            title,
            frame_offsets,
        }
    }

    pub fn frame_offsets(&self) -> &[u64] {
        &self.frame_offsets
    }

    /// 校验轨迹原子数与已加载拓扑原子数一致，否则拒绝播放
    pub fn validate_topology(&self, topology_atom_count: usize) -> Result<(), CompatError> {
        validate_trajectory_topology(self, topology_atom_count)
    }
}

impl Trajectory for TrrTrajectory {
    fn frame_count(&self) -> usize {
        self.frames.len()
    }

    fn atom_count(&self) -> usize {
        self.atom_count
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

    fn title(&self) -> &str {
        &self.title
    }
}

/// 公共拓扑原子数一致性校验（轨迹原子数 != 拓扑原子数时明确拒绝播放）
pub fn validate_trajectory_topology(
    traj: &dyn Trajectory,
    topology_atom_count: usize,
) -> Result<(), CompatError> {
    let traj_atoms = traj.atom_count();
    if traj_atoms != topology_atom_count {
        return Err(CompatError::InvalidFormat {
            format: "Trajectory",
            line: 0,
            message: format!(
                "Trajectory '{}' atom count mismatch: trajectory has {} atoms, but topology has {} atoms; playback rejected",
                traj.title(),
                traj_atoms,
                topology_atom_count
            ),
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct TrrFrameHeader {
    box_size: usize,
    vir_size: usize,
    pres_size: usize,
    natoms: usize,
    step: i32,
    is_double: bool,
    time_ps: f64,
    payload_offset: u64,
    next_frame_offset: u64,
}

/// 基于帧字节偏移索引的 TRR 随机访问读取器（P6-05 契约）
///
/// 打开时仅扫描帧头建立 `frame_offsets`，随机访问 `frame(i)` 直接 `seek` 到对应字节偏移并解码该单帧。
pub struct IndexedTrrReader<R: Read + Seek> {
    reader: R,
    frame_offsets: Vec<u64>,
    atom_count: usize,
    title: String,
}

impl IndexedTrrReader<BufReader<File>> {
    /// 从磁盘文件打开 TRR 并建立帧偏移索引
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CompatError> {
        let p = path.as_ref();
        let file = File::open(p).map_err(|e| CompatError::InvalidFormat {
            format: "TRR",
            line: 0,
            message: format!("Failed to open TRR file '{}': {e}", p.display()),
        })?;
        let title = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("GROMACS TRR Trajectory")
            .to_string();
        Self::from_reader(BufReader::new(file), title)
    }
}

impl IndexedTrrReader<Cursor<Vec<u8>>> {
    /// 从字节缓冲创建带偏移索引的 TRR 读取器
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, CompatError> {
        Self::from_reader(Cursor::new(bytes), "GROMACS TRR Trajectory".to_string())
    }
}

impl<R: Read + Seek + Send> IndexedTrrReader<R> {
    pub fn from_reader(mut reader: R, title: String) -> Result<Self, CompatError> {
        let file_len = reader
            .seek(SeekFrom::End(0))
            .map_err(|e| CompatError::InvalidFormat {
                format: "TRR",
                line: 0,
                message: format!("Failed to determine TRR stream length: {e}"),
            })?;
        if file_len == 0 {
            return Err(CompatError::EmptyContent);
        }
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| CompatError::InvalidFormat {
                format: "TRR",
                line: 0,
                message: format!("Failed to rewind TRR stream: {e}"),
            })?;

        let mut frame_offsets = Vec::new();
        let mut system_atom_count: Option<usize> = None;
        let mut pos = 0u64;

        while pos < file_len {
            let hdr = parse_trr_header_at(&mut reader, pos, file_len, frame_offsets.len())?;
            if let Some(expected) = system_atom_count {
                if hdr.natoms != expected {
                    return Err(CompatError::InvalidFormat {
                        format: "TRR",
                        line: frame_offsets.len() + 1,
                        message: format!(
                            "Inconsistent atom count in frame {}: expected {}, found {}",
                            frame_offsets.len(),
                            expected,
                            hdr.natoms
                        ),
                    });
                }
            } else {
                system_atom_count = Some(hdr.natoms);
            }
            frame_offsets.push(pos);
            pos = hdr.next_frame_offset;
        }

        if frame_offsets.is_empty() {
            return Err(CompatError::EmptyContent);
        }

        Ok(Self {
            reader,
            frame_offsets,
            atom_count: system_atom_count.unwrap_or(0),
            title,
        })
    }

    pub fn frame_offsets(&self) -> &[u64] {
        &self.frame_offsets
    }

    pub fn validate_topology(&self, topology_atom_count: usize) -> Result<(), CompatError> {
        validate_trajectory_topology(self, topology_atom_count)
    }

    fn read_frame_internal(&mut self, index: usize) -> Result<TrajectoryFrame, CompatError> {
        let offset = *self
            .frame_offsets
            .get(index)
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "TRR",
                line: index + 1,
                message: format!(
                    "Frame index {index} out of bounds (total {})",
                    self.frame_offsets.len()
                ),
            })?;
        let file_len =
            self.reader
                .seek(SeekFrom::End(0))
                .map_err(|e| CompatError::InvalidFormat {
                    format: "TRR",
                    line: index + 1,
                    message: format!("Seek error: {e}"),
                })?;
        let hdr = parse_trr_header_at(&mut self.reader, offset, file_len, index)?;
        self.reader
            .seek(SeekFrom::Start(hdr.payload_offset))
            .map_err(|e| CompatError::InvalidFormat {
                format: "TRR",
                line: index + 1,
                message: format!("Seek to TRR frame payload failed: {e}"),
            })?;

        // 1. Box 3x3 (nm -> Å, 支持正交与三斜)
        let mut unit_cell = None;
        if hdr.box_size > 0 {
            let mut m = [[0.0f64; 3]; 3];
            for row in &mut m {
                for cell_val in row.iter_mut() {
                    *cell_val = if hdr.is_double {
                        read_f64_be_stream(&mut self.reader)? * 10.0
                    } else {
                        read_f32_be_stream(&mut self.reader)? as f64 * 10.0
                    };
                }
            }
            unit_cell = unit_cell_from_lattice_angstrom(m);
        }

        // 2. Skip virial & pressure
        let skip_vp = (hdr.vir_size + hdr.pres_size) as i64;
        if skip_vp > 0 {
            self.reader.seek(SeekFrom::Current(skip_vp)).map_err(|e| {
                CompatError::InvalidFormat {
                    format: "TRR",
                    line: index + 1,
                    message: format!("Failed to skip virial/pressure: {e}"),
                }
            })?;
        }

        // 3. Coordinates (nm -> Å)
        let mut positions = Vec::with_capacity(hdr.natoms);
        for _ in 0..hdr.natoms {
            let (x, y, z) = if hdr.is_double {
                (
                    (read_f64_be_stream(&mut self.reader)? * 10.0) as f32,
                    (read_f64_be_stream(&mut self.reader)? * 10.0) as f32,
                    (read_f64_be_stream(&mut self.reader)? * 10.0) as f32,
                )
            } else {
                (
                    read_f32_be_stream(&mut self.reader)? * 10.0,
                    read_f32_be_stream(&mut self.reader)? * 10.0,
                    read_f32_be_stream(&mut self.reader)? * 10.0,
                )
            };
            positions.push([x, y, z]);
        }

        Ok(TrajectoryFrame::new(
            hdr.step,
            hdr.time_ps,
            positions,
            unit_cell,
        ))
    }
}

impl<R: Read + Seek + Send> Trajectory for IndexedTrrReader<R> {
    fn frame_count(&self) -> usize {
        self.frame_offsets.len()
    }

    fn atom_count(&self) -> usize {
        self.atom_count
    }

    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        if index >= self.frame_offsets.len() {
            return Err(TrajectoryError::FrameOutOfBounds {
                index,
                total: self.frame_offsets.len(),
            });
        }
        self.read_frame_internal(index)
            .map_err(|e| TrajectoryError::Io(e.to_string()))
    }

    fn title(&self) -> &str {
        &self.title
    }
}

fn parse_trr_header_at<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    file_len: u64,
    frame_idx: usize,
) -> Result<TrrFrameHeader, CompatError> {
    if offset + 4 > file_len {
        return Err(CompatError::TruncatedData {
            format: "TRR",
            expected: "At least 4 bytes for TRR magic".to_string(),
            found: format!("{} bytes", file_len.saturating_sub(offset)),
        });
    }
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|e| CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: format!("Failed to seek to offset {offset}: {e}"),
        })?;

    let magic = read_i32_be_stream(reader)?;
    if magic != TRR_MAGIC {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: format!(
                "Invalid TRR magic number: expected {TRR_MAGIC}, got {magic} (check endianness/corruption)"
            ),
        });
    }

    let mut cur = offset + 4;
    if cur + 4 > file_len {
        return Err(CompatError::TruncatedData {
            format: "TRR",
            expected: "Version length header".to_string(),
            found: "EOF".to_string(),
        });
    }
    let ver_slen = read_i32_be_stream(reader)?;
    cur += 4;
    if !(0..=4096).contains(&ver_slen) {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: format!("Invalid TRR version string length {ver_slen}"),
        });
    }

    // 标准 GROMACS XDR TRR 写 slen = strlen + 1 后再由 xdr_string 写 strlen + 4字节对齐串；
    // 若 ver_slen == 0 则无后续字符串（兼容简化单帧写入）
    if ver_slen > 0 {
        if cur + 4 > file_len {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: "TRR XDR version string".to_string(),
                found: "EOF".to_string(),
            });
        }
        let next_word = read_i32_be_stream(reader)?;
        let (str_bytes_padded, consumed_extra) =
            if next_word == ver_slen - 1 || next_word == ver_slen {
                (((next_word as usize) + 3) & !3, 4u64)
            } else {
                // 回退 4 字节，按单长度字段格式解析
                reader
                    .seek(SeekFrom::Start(cur))
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "TRR",
                        line: frame_idx + 1,
                        message: format!("Seek rollback failed: {e}"),
                    })?;
                (((ver_slen as usize) + 3) & !3, 0u64)
            };
        cur += consumed_extra;
        if cur + (str_bytes_padded as u64) > file_len {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: format!("{str_bytes_padded} version string bytes"),
                found: format!("{} bytes", file_len.saturating_sub(cur)),
            });
        }
        reader
            .seek(SeekFrom::Current(str_bytes_padded as i64))
            .map_err(|e| CompatError::InvalidFormat {
                format: "TRR",
                line: frame_idx + 1,
                message: format!("Failed to skip version string: {e}"),
            })?;
        cur += str_bytes_padded as u64;
    }

    // 13 * 4 = 52 bytes block size header
    if cur + 52 > file_len {
        return Err(CompatError::TruncatedData {
            format: "TRR",
            expected: "52 bytes TRR block sizes header".to_string(),
            found: format!("{} bytes", file_len.saturating_sub(cur)),
        });
    }

    let ir_size = read_nonneg_i32(reader, frame_idx + 1, "ir_size")?;
    let e_size = read_nonneg_i32(reader, frame_idx + 1, "e_size")?;
    let box_size = read_nonneg_i32(reader, frame_idx + 1, "box_size")?;
    let vir_size = read_nonneg_i32(reader, frame_idx + 1, "vir_size")?;
    let pres_size = read_nonneg_i32(reader, frame_idx + 1, "pres_size")?;
    let top_size = read_nonneg_i32(reader, frame_idx + 1, "top_size")?;
    let sym_size = read_nonneg_i32(reader, frame_idx + 1, "sym_size")?;
    let x_size = read_nonneg_i32(reader, frame_idx + 1, "x_size")?;
    let v_size = read_nonneg_i32(reader, frame_idx + 1, "v_size")?;
    let f_size = read_nonneg_i32(reader, frame_idx + 1, "f_size")?;
    let natoms = read_nonneg_i32(reader, frame_idx + 1, "natoms")?;
    let step = read_i32_be_stream(reader)?;
    let _nre = read_i32_be_stream(reader)?;
    cur += 52;
    let _ = (ir_size, e_size, top_size, sym_size);

    if natoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: "TRR frame specifies 0 atoms".to_string(),
        });
    }
    if x_size == 0 {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: "TRR frame contains no coordinates (x_size == 0)".to_string(),
        });
    }
    if box_size != 0 && box_size != 36 && box_size != 72 {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: format!("Invalid TRR box_size {box_size} (expected 0, 36, or 72)"),
        });
    }

    let is_double = if box_size > 0 {
        box_size == 72
    } else {
        x_size == natoms.saturating_mul(24)
    };
    let expected_x_size = natoms
        .checked_mul(if is_double { 24 } else { 12 })
        .ok_or_else(|| CompatError::SecurityLimitExceeded("TRR x_size overflow".to_string()))?;
    if x_size != expected_x_size {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_idx + 1,
            message: format!(
                "Bad TRR coordinate block length: expected {expected_x_size} bytes for {natoms} atoms, got {x_size}"
            ),
        });
    }

    // Time & lambda
    let time_ps = if is_double {
        if cur + 16 > file_len {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: "16 bytes double time/lambda".to_string(),
                found: "EOF".to_string(),
            });
        }
        let t = read_f64_be_stream(reader)?;
        let _lambda = read_f64_be_stream(reader)?;
        cur += 16;
        t
    } else {
        if cur + 8 > file_len {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: "8 bytes float time/lambda".to_string(),
                found: "EOF".to_string(),
            });
        }
        let t = read_f32_be_stream(reader)? as f64;
        let _lambda = read_f32_be_stream(reader)?;
        cur += 8;
        t
    };

    let payload_offset = cur;
    let payload_len = (box_size as u64)
        .checked_add(vir_size as u64)
        .and_then(|s| s.checked_add(pres_size as u64))
        .and_then(|s| s.checked_add(x_size as u64))
        .and_then(|s| s.checked_add(v_size as u64))
        .and_then(|s| s.checked_add(f_size as u64))
        .ok_or_else(|| {
            CompatError::SecurityLimitExceeded("TRR payload size overflow".to_string())
        })?;
    let next_frame_offset = payload_offset.checked_add(payload_len).ok_or_else(|| {
        CompatError::SecurityLimitExceeded("TRR frame offset overflow".to_string())
    })?;
    if next_frame_offset > file_len {
        return Err(CompatError::TruncatedData {
            format: "TRR",
            expected: format!("Frame payload ({payload_len} bytes)"),
            found: format!(
                "{} bytes before EOF",
                file_len.saturating_sub(payload_offset)
            ),
        });
    }

    Ok(TrrFrameHeader {
        box_size,
        vir_size,
        pres_size,
        natoms,
        step,
        is_double,
        time_ps,
        payload_offset,
        next_frame_offset,
    })
}

fn read_nonneg_i32<R: Read>(
    reader: &mut R,
    frame_no: usize,
    field: &str,
) -> Result<usize, CompatError> {
    let val = read_i32_be_stream(reader)?;
    if val < 0 {
        return Err(CompatError::InvalidFormat {
            format: "TRR",
            line: frame_no,
            message: format!("Negative TRR block size {field}={val}"),
        });
    }
    Ok(val as usize)
}

fn read_i32_be_stream<R: Read>(reader: &mut R) -> Result<i32, CompatError> {
    let mut b = [0u8; 4];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "TRR",
            expected: "4 bytes i32".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(i32::from_be_bytes(b))
}

fn read_f32_be_stream<R: Read>(reader: &mut R) -> Result<f32, CompatError> {
    let mut b = [0u8; 4];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "TRR",
            expected: "4 bytes f32".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(f32::from_be_bytes(b))
}

fn read_f64_be_stream<R: Read>(reader: &mut R) -> Result<f64, CompatError> {
    let mut b = [0u8; 8];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "TRR",
            expected: "8 bytes f64".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(f64::from_be_bytes(b))
}

/// 解析 TRR 二进制流（F7-02 / P6-05 契约公开函数）
pub fn read_trr(data: &[u8]) -> Result<TrrTrajectory, CompatError> {
    if data.is_empty() {
        return Err(CompatError::EmptyContent);
    }
    let mut indexed = IndexedTrrReader::from_bytes(data.to_vec())?;
    let nframes = indexed.frame_count();
    let natoms = indexed.atom_count();
    let offsets = indexed.frame_offsets().to_vec();
    let mut frames = Vec::with_capacity(nframes);
    for i in 0..nframes {
        frames.push(indexed.read_frame_internal(i)?);
    }
    Ok(TrrTrajectory::with_offsets(
        frames,
        natoms,
        "GROMACS TRR Trajectory".to_string(),
        offsets,
    ))
}

/// 构造标准的 GROMACS 单精度 TRR 帧二进制流（辅助函数 / Golden 测试）
pub fn write_trr_frame(
    step: i32,
    time_ps: f32,
    box_nm: Option<[f32; 9]>,
    coords_nm: &[[f32; 3]],
) -> Vec<u8> {
    let mut out = Vec::new();
    let natoms = coords_nm.len() as i32;

    // Magic (1993)
    out.extend_from_slice(&TRR_MAGIC.to_be_bytes());

    // Standard GROMACS XDR version string: slen=13, xdr_string len=12, "GMX_trn_file"
    let ver = b"GMX_trn_file";
    out.extend_from_slice(&((ver.len() + 1) as i32).to_be_bytes());
    out.extend_from_slice(&(ver.len() as i32).to_be_bytes());
    out.extend_from_slice(ver);

    let box_size = if box_nm.is_some() { 36i32 } else { 0i32 };
    let x_size = natoms * 3 * 4;

    out.extend_from_slice(&0i32.to_be_bytes()); // ir_size
    out.extend_from_slice(&0i32.to_be_bytes()); // e_size
    out.extend_from_slice(&box_size.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // vir_size
    out.extend_from_slice(&0i32.to_be_bytes()); // pres_size
    out.extend_from_slice(&0i32.to_be_bytes()); // top_size
    out.extend_from_slice(&0i32.to_be_bytes()); // sym_size
    out.extend_from_slice(&x_size.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // v_size
    out.extend_from_slice(&0i32.to_be_bytes()); // f_size
    out.extend_from_slice(&natoms.to_be_bytes());
    out.extend_from_slice(&step.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // nre

    out.extend_from_slice(&time_ps.to_be_bytes());
    out.extend_from_slice(&0.0f32.to_be_bytes()); // lambda

    if let Some(b) = box_nm {
        for v in b {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }

    for pos in coords_nm {
        out.extend_from_slice(&pos[0].to_be_bytes());
        out.extend_from_slice(&pos[1].to_be_bytes());
        out.extend_from_slice(&pos[2].to_be_bytes());
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn push_i32(out: &mut Vec<u8>, value: i32) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    fn push_f64(out: &mut Vec<u8>, value: f64) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    fn write_double_trr_frame(
        step: i32,
        time_ps: f64,
        box_nm: [f64; 9],
        coords_nm: &[[f64; 3]],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let natoms = coords_nm.len() as i32;
        let version = b"GMX_trn_file";

        push_i32(&mut out, TRR_MAGIC);
        push_i32(&mut out, (version.len() + 1) as i32);
        push_i32(&mut out, version.len() as i32);
        out.extend_from_slice(version);
        push_i32(&mut out, 0); // ir_size
        push_i32(&mut out, 0); // e_size
        push_i32(&mut out, 72); // box_size
        push_i32(&mut out, 0); // vir_size
        push_i32(&mut out, 0); // pres_size
        push_i32(&mut out, 0); // top_size
        push_i32(&mut out, 0); // sym_size
        push_i32(&mut out, natoms * 3 * 8); // x_size
        push_i32(&mut out, 0); // v_size
        push_i32(&mut out, 0); // f_size
        push_i32(&mut out, natoms);
        push_i32(&mut out, step);
        push_i32(&mut out, 0); // nre
        push_f64(&mut out, time_ps);
        push_f64(&mut out, 0.0); // lambda
        for value in box_nm {
            push_f64(&mut out, value);
        }
        for position in coords_nm {
            for value in position {
                push_f64(&mut out, *value);
            }
        }
        out
    }

    #[test]
    fn parses_header_and_converts_float32_coordinates_and_box_to_angstrom() {
        let bytes = write_trr_frame(
            7,
            2.5,
            Some([2.0, 0.0, 0.0, 0.5, 3.0, 0.0, 0.1, 0.2, 4.0]),
            &[[1.25, 2.5, 3.75]],
        );
        let file_len = bytes.len() as u64;
        let header = parse_trr_header_at(&mut Cursor::new(bytes.clone()), 0, file_len, 0)
            .expect("valid float32 TRR header");

        assert_eq!(header.box_size, 36);
        assert_eq!(header.natoms, 1);
        assert_eq!(header.step, 7);
        assert!(!header.is_double);
        assert!((header.time_ps - 2.5).abs() < f64::EPSILON);
        assert_eq!(header.next_frame_offset, file_len);

        let mut reader = IndexedTrrReader::from_bytes(bytes).expect("index valid TRR");
        let frame = reader.frame(0).expect("read indexed frame");
        assert_eq!(frame.positions, vec![[12.5, 25.0, 37.5]]);
        let cell = frame.cell.expect("TRR box becomes a unit cell");
        let expected_matrix = [[20.0, 0.0, 0.0], [5.0, 30.0, 0.0], [1.0, 2.0, 40.0]];
        for (actual_row, expected_row) in cell.matrix_angstrom.iter().zip(expected_matrix) {
            for (actual, expected) in actual_row.iter().zip(expected_row) {
                assert!((actual - expected).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn detects_float64_precision_and_converts_payload() {
        let bytes = write_double_trr_frame(
            11,
            12.345678901234,
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            &[[1.234567890123, 2.345678901234, 3.456789012345]],
        );
        let file_len = bytes.len() as u64;
        let header = parse_trr_header_at(&mut Cursor::new(bytes.clone()), 0, file_len, 0)
            .expect("valid float64 TRR header");

        assert_eq!(header.box_size, 72);
        assert!(header.is_double);
        assert!((header.time_ps - 12.345678901234).abs() < 1e-12);

        let mut reader = IndexedTrrReader::from_bytes(bytes).expect("index float64 TRR");
        let frame = reader.frame(0).expect("read float64 frame");
        assert_eq!(frame.step, 11);
        assert!((frame.positions[0][0] - 12.345678_f32).abs() < 1e-5);
        assert!((frame.positions[0][1] - 23.456789_f32).abs() < 1e-5);
        assert!((frame.positions[0][2] - 34.567_89_f32).abs() < 1e-5);
    }

    #[test]
    fn indexes_multiple_frames_for_random_access_and_guards_bounds() {
        let mut bytes = write_trr_frame(1, 0.25, None, &[[1.0, 0.0, 0.0]]);
        bytes.extend_from_slice(&write_trr_frame(2, 0.5, None, &[[2.0, 0.0, 0.0]]));
        let mut reader = IndexedTrrReader::from_bytes(bytes).expect("index two TRR frames");

        assert_eq!(reader.frame_count(), 2);
        assert_eq!(reader.atom_count(), 1);
        assert_eq!(reader.frame_offsets().len(), 2);
        assert!(reader.frame_offsets()[1] > reader.frame_offsets()[0]);
        assert_eq!(reader.frame(1).expect("random access frame 1").step, 2);
        assert_eq!(reader.frame(0).expect("random access frame 0").step, 1);
        assert!(matches!(
            reader.frame(2),
            Err(TrajectoryError::FrameOutOfBounds { index: 2, total: 2 })
        ));
    }

    #[test]
    fn rejects_truncated_and_invalid_magic_streams() {
        let valid = write_trr_frame(0, 0.0, None, &[[1.0, 2.0, 3.0]]);
        assert!(matches!(
            read_trr(&valid[..20]),
            Err(CompatError::TruncatedData { .. })
        ));

        let mut invalid_magic = valid;
        invalid_magic[0..4].copy_from_slice(&1234i32.to_be_bytes());
        assert!(matches!(
            read_trr(&invalid_magic),
            Err(CompatError::InvalidFormat { .. })
        ));
    }
}
