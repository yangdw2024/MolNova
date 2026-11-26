//! CHARMM / NAMD DCD Binary Trajectory Parser & Indexed Random-Access Reader (F7-02 / P6-05)
//!
//! 支持 CHARMM/NAMD/OpenMM/MDAnalysis 标准 Fortran 无格式 DCD 二进制轨迹：
//! - 自动嗅探大小端（Little-Endian 与 Big-Endian），严格校验每一块 Fortran 记录前后长度标记
//! - 完整解析 CORD 标志、20 整型 icntrl 头、Unit Cell (6 维晶胞参数，兼容 cos(angle) 与角度制)、X/Y/Z 独立数组块
//! - 提供 [`IndexedDcdReader`] 帧偏移索引 O(1) 随机访问与拓扑原子数一致性校验

use crate::error::CompatError;
use crate::trr::validate_trajectory_topology;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// 内存态 DCD 轨迹（兼容 F7-02 `read_dcd` 契约）
#[derive(Debug)]
pub struct DcdTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
    is_little_endian: bool,
    frame_offsets: Vec<u64>,
}

impl DcdTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
            is_little_endian: true,
            frame_offsets: Vec::new(),
        }
    }

    pub fn is_little_endian(&self) -> bool {
        self.is_little_endian
    }

    pub fn frame_offsets(&self) -> &[u64] {
        &self.frame_offsets
    }

    pub fn validate_topology(&self, topology_atom_count: usize) -> Result<(), CompatError> {
        validate_trajectory_topology(self, topology_atom_count)
    }
}

impl Trajectory for DcdTrajectory {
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

/// 基于帧偏移索引的 DCD 随机访问读取器（P6-05 契约）
pub struct IndexedDcdReader<R: Read + Seek> {
    reader: R,
    is_little_endian: bool,
    atom_count: usize,
    has_unit_cell: bool,
    timestep_ps: f64,
    frame_offsets: Vec<u64>,
    title: String,
}

impl IndexedDcdReader<BufReader<File>> {
    /// 从磁盘文件打开 DCD 并建立帧偏移索引
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CompatError> {
        let p = path.as_ref();
        let file = File::open(p).map_err(|e| CompatError::InvalidFormat {
            format: "DCD",
            line: 0,
            message: format!("Failed to open DCD file '{}': {e}", p.display()),
        })?;
        let title = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("CHARMM/NAMD DCD Trajectory")
            .to_string();
        Self::from_reader(BufReader::new(file), title)
    }
}

impl IndexedDcdReader<Cursor<Vec<u8>>> {
    /// 从字节缓冲创建带偏移索引的 DCD 读取器
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, CompatError> {
        Self::from_reader(Cursor::new(bytes), "CHARMM/NAMD DCD Trajectory".to_string())
    }
}

impl<R: Read + Seek + Send> IndexedDcdReader<R> {
    pub fn from_reader(mut reader: R, title: String) -> Result<Self, CompatError> {
        let file_len = reader
            .seek(SeekFrom::End(0))
            .map_err(|e| CompatError::InvalidFormat {
                format: "DCD",
                line: 0,
                message: format!("Failed to determine DCD length: {e}"),
            })?;
        if file_len == 0 {
            return Err(CompatError::EmptyContent);
        }
        if file_len < 100 {
            return Err(CompatError::TruncatedData {
                format: "DCD",
                expected: "At least 100 bytes for DCD header".to_string(),
                found: format!("{file_len} bytes"),
            });
        }
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| CompatError::InvalidFormat {
                format: "DCD",
                line: 0,
                message: format!("Seek start failed: {e}"),
            })?;

        // 1. Sniff endianness from Fortran record header (must be 84 in LE or BE)
        let mut raw_hdr_bytes = [0u8; 4];
        reader
            .read_exact(&mut raw_hdr_bytes)
            .map_err(|_| CompatError::TruncatedData {
                format: "DCD",
                expected: "4-byte header record marker".to_string(),
                found: "EOF".to_string(),
            })?;
        let le_val = u32::from_le_bytes(raw_hdr_bytes);
        let be_val = u32::from_be_bytes(raw_hdr_bytes);
        let is_little_endian = if le_val == 84 {
            true
        } else if be_val == 84 {
            false
        } else {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 1,
                message: format!(
                    "Invalid DCD header block size / endianness: expected 84 (LE or BE), got LE={le_val}, BE={be_val}"
                ),
            });
        };

        let mut cord = [0u8; 4];
        reader
            .read_exact(&mut cord)
            .map_err(|_| CompatError::TruncatedData {
                format: "DCD",
                expected: "4-byte CORD magic".to_string(),
                found: "EOF".to_string(),
            })?;
        if &cord != b"CORD" {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 1,
                message: format!("Expected 'CORD' magic, found '{cord:?}'"),
            });
        }

        // Standard CHARMM 20-int icntrl array (80 bytes)
        let mut icntrl = [0i32; 20];
        for slot in &mut icntrl {
            *slot = read_i32_stream(&mut reader, is_little_endian)?;
        }

        let end_header_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
        if end_header_len != 84 {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 1,
                message: format!(
                    "Mismatched DCD header Fortran footer length: expected 84, got {end_header_len}"
                ),
            });
        }

        let nfile = if icntrl[0] > 0 { icntrl[0] as usize } else { 0 };
        let nsavc = icntrl[2];
        let has_unit_cell = icntrl[10] != 0;
        let timestep_ps = if nsavc > 0 {
            nsavc as f64 * 0.001
        } else {
            0.001
        };

        // 2. Title Record
        let title_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
        let cur_pos = reader.stream_position().unwrap_or(0);
        if cur_pos + (title_len as u64) + 4 > file_len {
            return Err(CompatError::TruncatedData {
                format: "DCD",
                expected: format!("{title_len} bytes title record"),
                found: "EOF".to_string(),
            });
        }
        reader
            .seek(SeekFrom::Current(title_len as i64))
            .map_err(|e| CompatError::InvalidFormat {
                format: "DCD",
                line: 2,
                message: format!("Seek over title failed: {e}"),
            })?;
        let end_title_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
        if end_title_len != title_len {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 2,
                message: format!(
                    "Mismatched title record Fortran footer length: expected {title_len}, got {end_title_len}"
                ),
            });
        }

        // 3. Atom count record (4 bytes)
        let natom_rec_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
        if natom_rec_len != 4 {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 3,
                message: format!("Expected 4-byte atom count record, got {natom_rec_len}"),
            });
        }
        let raw_natoms = read_i32_stream(&mut reader, is_little_endian)?;
        let end_natom_rec_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
        if end_natom_rec_len != 4 {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 3,
                message: format!(
                    "Mismatched atom count Fortran footer length: expected 4, got {end_natom_rec_len}"
                ),
            });
        }
        if raw_natoms <= 0 {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: 3,
                message: format!("Atom count in DCD must be > 0, got {raw_natoms}"),
            });
        }
        let atom_count = raw_natoms as usize;
        let coord_block_bytes = atom_count
            .checked_mul(4)
            .ok_or_else(|| CompatError::SecurityLimitExceeded("DCD coord block overflow".into()))?;

        // 4. Index frame offsets while strictly validating every Fortran record header & footer
        let mut frame_offsets = Vec::new();
        let mut cur = reader.stream_position().unwrap_or(0);
        while cur < file_len {
            let frame_start = cur;
            let frame_line = frame_offsets.len() + 4;
            if cur + 4 > file_len {
                return Err(CompatError::TruncatedData {
                    format: "DCD",
                    expected: "Frame start Fortran marker".to_string(),
                    found: format!("{} bytes", file_len.saturating_sub(cur)),
                });
            }

            let first_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
            cur += 4;

            // Optional unit cell block (48 bytes = 6 f64)
            let x_rec_len = if first_len == 48 || (has_unit_cell && first_len != coord_block_bytes)
            {
                if first_len != 48 {
                    return Err(CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!(
                            "Invalid DCD unit cell Fortran block size: expected 48, got {first_len}"
                        ),
                    });
                }
                if cur + 48 + 4 > file_len {
                    return Err(CompatError::TruncatedData {
                        format: "DCD",
                        expected: "48-byte unit cell block + footer".to_string(),
                        found: "EOF".to_string(),
                    });
                }
                reader
                    .seek(SeekFrom::Current(48))
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!("Seek over unit cell failed: {e}"),
                    })?;
                let end_cell = read_u32_stream(&mut reader, is_little_endian)? as usize;
                if end_cell != 48 {
                    return Err(CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!(
                            "Mismatched unit cell Fortran footer length: expected 48, got {end_cell}"
                        ),
                    });
                }
                cur += 52;
                if cur + 4 > file_len {
                    return Err(CompatError::TruncatedData {
                        format: "DCD",
                        expected: "X coordinate block header".to_string(),
                        found: "EOF".to_string(),
                    });
                }
                let xl = read_u32_stream(&mut reader, is_little_endian)? as usize;
                cur += 4;
                xl
            } else {
                first_len
            };

            // Validate X, Y, Z coordinate Fortran blocks
            for (axis_idx, axis_name) in ["X", "Y", "Z"].iter().enumerate() {
                let rec_len = if axis_idx == 0 {
                    x_rec_len
                } else {
                    if cur + 4 > file_len {
                        return Err(CompatError::TruncatedData {
                            format: "DCD",
                            expected: format!("{axis_name} coordinate block header"),
                            found: "EOF".to_string(),
                        });
                    }
                    let l = read_u32_stream(&mut reader, is_little_endian)? as usize;
                    cur += 4;
                    l
                };
                if rec_len != coord_block_bytes {
                    return Err(CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!(
                            "Expected {axis_name} Fortran block size {coord_block_bytes}, found {rec_len}"
                        ),
                    });
                }
                if cur + (coord_block_bytes as u64) + 4 > file_len {
                    return Err(CompatError::TruncatedData {
                        format: "DCD",
                        expected: format!(
                            "{axis_name} coordinate payload ({coord_block_bytes} bytes) + footer"
                        ),
                        found: "EOF".to_string(),
                    });
                }
                reader
                    .seek(SeekFrom::Current(coord_block_bytes as i64))
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!("Seek over {axis_name} block failed: {e}"),
                    })?;
                let end_len = read_u32_stream(&mut reader, is_little_endian)? as usize;
                if end_len != coord_block_bytes {
                    return Err(CompatError::InvalidFormat {
                        format: "DCD",
                        line: frame_line,
                        message: format!(
                            "Mismatched {axis_name} Fortran footer length: expected {coord_block_bytes}, got {end_len}"
                        ),
                    });
                }
                cur += (coord_block_bytes as u64) + 4;
            }

            frame_offsets.push(frame_start);
            if nfile > 0 && frame_offsets.len() >= nfile {
                break;
            }
        }

        if frame_offsets.is_empty() {
            return Err(CompatError::EmptyContent);
        }

        Ok(Self {
            reader,
            is_little_endian,
            atom_count,
            has_unit_cell,
            timestep_ps,
            frame_offsets,
            title,
        })
    }

    pub fn is_little_endian(&self) -> bool {
        self.is_little_endian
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
                format: "DCD",
                line: index + 4,
                message: format!(
                    "Frame index {index} out of bounds (total {})",
                    self.frame_offsets.len()
                ),
            })?;
        self.reader
            .seek(SeekFrom::Start(offset))
            .map_err(|e| CompatError::InvalidFormat {
                format: "DCD",
                line: index + 4,
                message: format!("Seek to frame {index} failed: {e}"),
            })?;

        let coord_block_bytes = self.atom_count * 4;
        let le = self.is_little_endian;
        let first_len = read_u32_stream(&mut self.reader, le)? as usize;

        let mut cell = None;
        let x_len = if first_len == 48 || (self.has_unit_cell && first_len != coord_block_bytes) {
            let a = read_f64_stream(&mut self.reader, le)?;
            let g_raw = read_f64_stream(&mut self.reader, le)?;
            let b = read_f64_stream(&mut self.reader, le)?;
            let b_raw = read_f64_stream(&mut self.reader, le)?;
            let a_raw = read_f64_stream(&mut self.reader, le)?;
            let c = read_f64_stream(&mut self.reader, le)?;
            let _end_cell = read_u32_stream(&mut self.reader, le)?;
            if a > 0.0 && b > 0.0 && c > 0.0 {
                let alpha = decode_dcd_angle(a_raw);
                let beta = decode_dcd_angle(b_raw);
                let gamma = decode_dcd_angle(g_raw);
                cell = UnitCell::from_pdb_cryst1(a, b, c, alpha, beta, gamma);
            }
            read_u32_stream(&mut self.reader, le)? as usize
        } else {
            first_len
        };

        debug_assert_eq!(x_len, coord_block_bytes);
        let mut xs = Vec::with_capacity(self.atom_count);
        for _ in 0..self.atom_count {
            xs.push(read_f32_stream(&mut self.reader, le)?);
        }
        let _ = read_u32_stream(&mut self.reader, le)?;

        let _ = read_u32_stream(&mut self.reader, le)?;
        let mut ys = Vec::with_capacity(self.atom_count);
        for _ in 0..self.atom_count {
            ys.push(read_f32_stream(&mut self.reader, le)?);
        }
        let _ = read_u32_stream(&mut self.reader, le)?;

        let _ = read_u32_stream(&mut self.reader, le)?;
        let mut zs = Vec::with_capacity(self.atom_count);
        for _ in 0..self.atom_count {
            zs.push(read_f32_stream(&mut self.reader, le)?);
        }
        let _ = read_u32_stream(&mut self.reader, le)?;

        let mut positions = Vec::with_capacity(self.atom_count);
        for i in 0..self.atom_count {
            positions.push([xs[i], ys[i], zs[i]]);
        }

        Ok(TrajectoryFrame::new(
            index as i32,
            index as f64 * self.timestep_ps,
            positions,
            cell,
        ))
    }
}

impl<R: Read + Seek + Send> Trajectory for IndexedDcdReader<R> {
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

/// 兼容 CHARMM/NAMD cos(angle) 与角度制两种 DCD 晶胞角存储约定
fn decode_dcd_angle(raw: f64) -> f64 {
    if !raw.is_finite() {
        return 90.0;
    }
    if (-1.0..=1.0).contains(&raw) {
        raw.clamp(-1.0, 1.0).acos().to_degrees()
    } else if raw > 1.0 && raw < 180.0 {
        raw
    } else {
        90.0
    }
}

fn read_u32_stream<R: Read>(reader: &mut R, le: bool) -> Result<u32, CompatError> {
    let mut b = [0u8; 4];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "DCD",
            expected: "4 bytes u32".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(if le {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    })
}

fn read_i32_stream<R: Read>(reader: &mut R, le: bool) -> Result<i32, CompatError> {
    let mut b = [0u8; 4];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "DCD",
            expected: "4 bytes i32".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(if le {
        i32::from_le_bytes(b)
    } else {
        i32::from_be_bytes(b)
    })
}

fn read_f32_stream<R: Read>(reader: &mut R, le: bool) -> Result<f32, CompatError> {
    let mut b = [0u8; 4];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "DCD",
            expected: "4 bytes f32".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(if le {
        f32::from_le_bytes(b)
    } else {
        f32::from_be_bytes(b)
    })
}

fn read_f64_stream<R: Read>(reader: &mut R, le: bool) -> Result<f64, CompatError> {
    let mut b = [0u8; 8];
    reader
        .read_exact(&mut b)
        .map_err(|_| CompatError::TruncatedData {
            format: "DCD",
            expected: "8 bytes f64".to_string(),
            found: "EOF".to_string(),
        })?;
    Ok(if le {
        f64::from_le_bytes(b)
    } else {
        f64::from_be_bytes(b)
    })
}

/// 解析 DCD 二进制字节流（F7-02 / P6-05 契约公开函数）
pub fn read_dcd(data: &[u8]) -> Result<DcdTrajectory, CompatError> {
    if data.is_empty() {
        return Err(CompatError::EmptyContent);
    }
    let mut indexed = IndexedDcdReader::from_bytes(data.to_vec())?;
    let nframes = indexed.frame_count();
    let natoms = indexed.atom_count();
    let is_le = indexed.is_little_endian();
    let offsets = indexed.frame_offsets().to_vec();
    let mut frames = Vec::with_capacity(nframes);
    for i in 0..nframes {
        frames.push(indexed.read_frame_internal(i)?);
    }
    Ok(DcdTrajectory {
        frames,
        atom_count: natoms,
        title: "CHARMM/NAMD DCD Trajectory".to_string(),
        is_little_endian: is_le,
        frame_offsets: offsets,
    })
}

/// 构造标准的 CHARMM/NAMD Little-Endian DCD 二进制字节流（辅助函数 / Golden 测试）
pub fn write_dcd(coords_per_frame: &[Vec<[f32; 3]>], unit_cell: Option<[f64; 6]>) -> Vec<u8> {
    write_dcd_with_endian(coords_per_frame, unit_cell, true)
}

/// 构造指定大小端序的标准 CHARMM/NAMD DCD 二进制字节流
pub fn write_dcd_with_endian(
    coords_per_frame: &[Vec<[f32; 3]>],
    unit_cell: Option<[f64; 6]>,
    little_endian: bool,
) -> Vec<u8> {
    let push_u32 = |out: &mut Vec<u8>, v: u32| {
        if little_endian {
            out.extend_from_slice(&v.to_le_bytes());
        } else {
            out.extend_from_slice(&v.to_be_bytes());
        }
    };
    let push_i32 = |out: &mut Vec<u8>, v: i32| {
        if little_endian {
            out.extend_from_slice(&v.to_le_bytes());
        } else {
            out.extend_from_slice(&v.to_be_bytes());
        }
    };
    let push_f32 = |out: &mut Vec<u8>, v: f32| {
        if little_endian {
            out.extend_from_slice(&v.to_le_bytes());
        } else {
            out.extend_from_slice(&v.to_be_bytes());
        }
    };
    let push_f64 = |out: &mut Vec<u8>, v: f64| {
        if little_endian {
            out.extend_from_slice(&v.to_le_bytes());
        } else {
            out.extend_from_slice(&v.to_be_bytes());
        }
    };

    let mut out = Vec::new();
    let nframes = coords_per_frame.len() as i32;
    let natoms = coords_per_frame.first().map(|f| f.len()).unwrap_or(0) as i32;

    // 1. Header (84 bytes payload = "CORD" + 20 * 4 bytes icntrl)
    push_u32(&mut out, 84);
    out.extend_from_slice(b"CORD");
    push_i32(&mut out, nframes); // icntrl[0] = NFILE
    push_i32(&mut out, 1); // icntrl[1] = ISTART
    push_i32(&mut out, 100); // icntrl[2] = NSAVC
    push_i32(&mut out, nframes * 100); // icntrl[3] = NSTEP
    for _ in 4..9 {
        push_i32(&mut out, 0);
    }
    push_f32(&mut out, 0.001); // icntrl[9] = DELTA
    let cell_flag = if unit_cell.is_some() { 1i32 } else { 0i32 };
    push_i32(&mut out, cell_flag); // icntrl[10] = has_unit_cell
    for _ in 11..19 {
        push_i32(&mut out, 0);
    }
    push_i32(&mut out, 24); // icntrl[19] = CHARMM version
    push_u32(&mut out, 84);

    // 2. Title (84 bytes)
    push_u32(&mut out, 84);
    push_i32(&mut out, 1);
    let mut title_buf = [b' '; 80];
    let title_str = b"MolNova DCD Trajectory";
    title_buf[..title_str.len()].copy_from_slice(title_str);
    out.extend_from_slice(&title_buf);
    push_u32(&mut out, 84);

    // 3. Natoms
    push_u32(&mut out, 4);
    push_i32(&mut out, natoms);
    push_u32(&mut out, 4);

    // 4. Frames
    let coord_bytes = (natoms as u32) * 4;
    for frame in coords_per_frame {
        if let Some(cell) = unit_cell {
            push_u32(&mut out, 48);
            for v in cell {
                push_f64(&mut out, v);
            }
            push_u32(&mut out, 48);
        }

        // X block
        push_u32(&mut out, coord_bytes);
        for pos in frame {
            push_f32(&mut out, pos[0]);
        }
        push_u32(&mut out, coord_bytes);

        // Y block
        push_u32(&mut out, coord_bytes);
        for pos in frame {
            push_f32(&mut out, pos[1]);
        }
        push_u32(&mut out, coord_bytes);

        // Z block
        push_u32(&mut out, coord_bytes);
        for pos in frame {
            push_f32(&mut out, pos[2]);
        }
        push_u32(&mut out, coord_bytes);
    }

    out
}

#[cfg(test)]
mod verify_p6_05_tests {
    use super::*;
    use crate::trr::{IndexedTrrReader, read_trr, write_trr_frame};
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };
    use serde::Deserialize;
    use std::path::PathBuf;

    #[derive(Deserialize)]
    struct MdaTrrFrameOracle {
        time_ps: f64,
        dimensions: [f64; 6],
        positions: Vec<[f64; 3]>,
    }

    #[derive(Deserialize)]
    struct MdaDcdFrameOracle {
        dimensions: [f64; 6],
        positions: Vec<[f64; 3]>,
    }

    #[derive(Deserialize)]
    struct MdaOracle {
        n_atoms: usize,
        trr: Vec<MdaTrrFrameOracle>,
        dcd: Vec<MdaDcdFrameOracle>,
    }

    fn traj_fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/trajectory")
            .join(name)
    }

    #[test]
    fn verify_p6_05_trr_dcd_indexed_random_access_mda_golden_and_errors() {
        let oracle_json = std::fs::read_to_string(traj_fixture("golden_mda_3frames_oracle.json"))
            .expect("MDAnalysis oracle JSON must exist");
        let oracle: MdaOracle = serde_json::from_str(&oracle_json).expect("valid oracle JSON");
        assert_eq!(oracle.n_atoms, 12);
        assert_eq!(oracle.trr.len(), 3);
        assert_eq!(oracle.dcd.len(), 3);

        // 1. 正例 A：真实 MDAnalysis 3 帧 TRR，建立偏移索引并乱序随机访问 [2, 0, 1]
        let mut trr_reader = IndexedTrrReader::open(traj_fixture("golden_mda_3frames.trr"))
            .expect("open real MDAnalysis TRR");
        assert_eq!(trr_reader.frame_count(), 3);
        assert_eq!(trr_reader.atom_count(), oracle.n_atoms);
        assert_eq!(trr_reader.frame_offsets().len(), 3);
        assert!(trr_reader.frame_offsets()[0] < trr_reader.frame_offsets()[1]);
        assert!(trr_reader.frame_offsets()[1] < trr_reader.frame_offsets()[2]);

        let mut last_frame = None;
        for &idx in &[2usize, 0, 1] {
            let f = trr_reader.frame(idx).expect("random access TRR frame");
            let exp = &oracle.trr[idx];
            assert!(
                (f.time_ps - exp.time_ps).abs() < 1e-3,
                "TRR frame {idx} time mismatch"
            );
            let cell = f.cell.expect("TRR frame must preserve UnitCell");
            assert!((cell.a - exp.dimensions[0]).abs() < 1e-2);
            assert!((cell.b - exp.dimensions[1]).abs() < 1e-2);
            assert!((cell.c - exp.dimensions[2]).abs() < 1e-2);
            for (a_i, pos) in f.positions.iter().enumerate() {
                for (k, &coord) in pos.iter().enumerate() {
                    assert!(
                        ((coord as f64) - exp.positions[a_i][k]).abs() < 1e-3,
                        "TRR frame {idx} atom {a_i} axis {k} mismatch: got {coord}, oracle {}",
                        exp.positions[a_i][k]
                    );
                }
            }
            if idx == 2 {
                last_frame = Some(f);
            }
        }

        // 2. 正例 B：真实 MDAnalysis 3 帧 DCD，建立偏移索引并乱序随机访问 [2, 0, 1]
        let mut dcd_reader = IndexedDcdReader::open(traj_fixture("golden_mda_3frames.dcd"))
            .expect("open real MDAnalysis DCD");
        assert_eq!(dcd_reader.frame_count(), 3);
        assert_eq!(dcd_reader.atom_count(), oracle.n_atoms);
        assert!(dcd_reader.is_little_endian());
        assert_eq!(dcd_reader.frame_offsets().len(), 3);

        for &idx in &[2usize, 0, 1] {
            let f = dcd_reader.frame(idx).expect("random access DCD frame");
            let exp = &oracle.dcd[idx];
            let cell = f.cell.expect("DCD frame must preserve UnitCell");
            assert!((cell.a - exp.dimensions[0]).abs() < 1e-2);
            assert!((cell.b - exp.dimensions[1]).abs() < 1e-2);
            assert!((cell.c - exp.dimensions[2]).abs() < 1e-2);
            for (a_i, pos) in f.positions.iter().enumerate() {
                for (k, &coord) in pos.iter().enumerate() {
                    assert!(
                        ((coord as f64) - exp.positions[a_i][k]).abs() < 1e-3,
                        "DCD frame {idx} atom {a_i} axis {k} mismatch"
                    );
                }
            }
        }

        // 3. 正例 C：Big-Endian 3 帧 DCD 嗅探与随机访问
        let be_frames = vec![
            vec![[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0]],
            vec![[1.5f32, 2.5, 3.5], [4.5, 5.5, 6.5]],
            vec![[2.0f32, 3.0, 4.0], [5.0, 6.0, 7.0]],
        ];
        let be_bytes =
            write_dcd_with_endian(&be_frames, Some([25.0, 0.0, 26.0, 0.0, 0.0, 27.0]), false);
        let mut be_reader = IndexedDcdReader::from_bytes(be_bytes).expect("parse Big-Endian DCD");
        assert!(!be_reader.is_little_endian());
        assert_eq!(be_reader.frame_count(), 3);
        let be_f2 = be_reader.frame(2).expect("BE frame 2");
        assert!((be_f2.positions[1][2] - 7.0).abs() < 1e-5);
        assert!((be_f2.cell.unwrap().c - 27.0).abs() < 1e-4);

        // 4. 反例 A：拓扑原子数不一致必须拒绝播放
        trr_reader
            .validate_topology(12)
            .expect("matching 12-atom topology succeeds");
        dcd_reader
            .validate_topology(12)
            .expect("matching 12-atom topology succeeds");
        let trr_mismatch = trr_reader
            .validate_topology(99)
            .expect_err("TRR topology count mismatch must be rejected");
        assert!(trr_mismatch.to_string().contains("atom count mismatch"));
        let dcd_mismatch = dcd_reader
            .validate_topology(5)
            .expect_err("DCD topology count mismatch must be rejected");
        assert!(dcd_mismatch.to_string().contains("atom count mismatch"));

        // 5. 反例 B：坏块长度、错误 Fortran footer、错误 endian/magic 明确报错
        let mut bad_trr = write_trr_frame(0, 0.0, None, &[[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]]);
        // 破坏 x_size（偏移: 4 magic + 4 slen + 4 len + 12 str + 7*4 sizes = 52）
        bad_trr[52..56].copy_from_slice(&999i32.to_be_bytes());
        let bad_trr_err = read_trr(&bad_trr).expect_err("bad TRR x_size must fail");
        assert!(
            bad_trr_err
                .to_string()
                .contains("Bad TRR coordinate block length")
        );

        let mut bad_dcd_endian = write_dcd(&be_frames, None);
        bad_dcd_endian[0..4].copy_from_slice(&0x12345678u32.to_le_bytes());
        assert!(read_dcd(&bad_dcd_endian).is_err());

        // 破坏 DCD 最后 4 字节 Z 块 Fortran footer
        let mut bad_dcd_footer = write_dcd(&be_frames, None);
        let n = bad_dcd_footer.len();
        bad_dcd_footer[n - 4..n].copy_from_slice(&777u32.to_le_bytes());
        let footer_err = read_dcd(&bad_dcd_footer).expect_err("corrupt DCD footer must fail");
        assert!(footer_err.to_string().contains("Fortran footer"));

        // 6. 真实 GPU 960x540 渲染第 2 帧轨迹结构为 scene.png
        let frame2 = last_frame.expect("frame 2 decoded");
        let mut mol = Molecule::new();
        mol.name = "MDAnalysis Golden TRR Frame 2".to_string();
        mol.cell = frame2.cell;
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "TRJ");
        for (i, pos) in frame2.positions.iter().enumerate() {
            let elem = if i % 3 == 0 {
                ElementIndex(6)
            } else if i % 3 == 1 {
                ElementIndex(7)
            } else {
                ElementIndex(8)
            };
            let nm = mol.atom_names.intern(&format!("A{}", i + 1));
            mol.atoms
                .positions
                .extend_from_slice(&[pos[0] as f64, pos[1] as f64, pos[2] as f64]);
            mol.atoms.elements.push(elem);
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload TRR frame");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.45, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-05 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_05_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_05_scene.png");
        assert!(out_png.exists());
    }
}
