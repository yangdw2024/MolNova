//! XTC — GROMACS XTC 压缩轨迹流式解析器与帧索引系统 (F6-01 / P5-02)
//!
//! 规范要求：
//! - 纯 Rust 实现 XDR Big-Endian 解码与完整 GROMACS `xdr3dfcoord` 坐标解压缩算法
//! - 支持真实 GROMACS XTC（含 `lsize` 字段）并向后兼容 F6-01 轻量未压缩测试帧
//! - 严格覆盖 `0 / 9 / 10 / 11` 原子边界（未压缩与压缩分支）、截断与恶意比特流安全拒绝（绝不 panic / OOM）
//! - 满足 F6-01 / P5-02 契约：`XtcReader::open`, `XtcReader::read_frame`, `XtcReader::frame_count`

use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use molnova_core::molecule::UnitCell;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const XTC_MAGIC: i32 = 1995;
const FIRSTIDX: usize = 9;
const MAGICINTS: [u32; 73] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 10, 12, 16, 20, 25, 32, 40, 50, 64, 80, 101, 128, 161, 203, 256,
    322, 406, 512, 645, 812, 1024, 1290, 1625, 2048, 2580, 3250, 4096, 5060, 6501, 8192, 10321,
    13003, 16384, 20642, 26007, 32768, 41285, 52015, 65536, 82570, 104031, 131072, 165140, 208063,
    262144, 330280, 416127, 524287, 660561, 832255, 1048576, 1321122, 1664510, 2097152, 2642245,
    3329021, 4194304, 5284491, 6658042, 8388607, 10568983, 13316085, 16777216,
];
const LASTIDX: usize = MAGICINTS.len();
/// 防止恶意畸形 XTC 单帧 `sizebytes` 触发 OOM 的保护上限（256 MiB）
const MAX_SAFE_XTC_FRAME_BYTES: usize = 256 * 1024 * 1024;

fn sizeofint(size: u32) -> usize {
    let mut num = 1u64;
    let mut num_of_bits = 0;
    while (size as u64) >= num && num_of_bits < 32 {
        num_of_bits += 1;
        num <<= 1;
    }
    num_of_bits
}

fn sizeofints(sizes: &[u32]) -> usize {
    let mut num_of_bytes = 1usize;
    let mut bytes = [0u32; 32];
    bytes[0] = 1;

    for &size in sizes {
        let mut tmp = 0u64;
        let mut bytecnt = 0;
        while bytecnt < num_of_bytes {
            tmp += (bytes[bytecnt] as u64) * (size as u64);
            bytes[bytecnt] = (tmp & 0xff) as u32;
            tmp >>= 8;
            bytecnt += 1;
        }
        while tmp != 0 && bytecnt < bytes.len() {
            bytes[bytecnt] = (tmp & 0xff) as u32;
            tmp >>= 8;
            bytecnt += 1;
        }
        num_of_bytes = bytecnt;
    }

    let mut num_of_bits = 0;
    let mut num = 1u32;
    num_of_bytes = num_of_bytes.saturating_sub(1);
    while bytes[num_of_bytes] >= num && num_of_bits < 32 {
        num_of_bits += 1;
        num = num.saturating_mul(2);
    }
    num_of_bits + num_of_bytes * 8
}

/// XDR 压缩坐标 BitStream 解包器（带全边界检查，截断/坏流绝不 panic）
struct BitStreamReader<'a> {
    data: &'a [u8],
    cnt: usize,
    lastbits: usize,
    lastbyte: u32,
}

impl<'a> BitStreamReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            cnt: 0,
            lastbits: 0,
            lastbyte: 0,
        }
    }

    fn decodebits(&mut self, mut num_of_bits: usize) -> Result<u32, TrajectoryError> {
        if num_of_bits > 32 {
            return Err(TrajectoryError::MalformedData(format!(
                "decodebits requested {num_of_bits} > 32 bits"
            )));
        }
        if num_of_bits == 0 {
            return Ok(0);
        }
        let mask = if num_of_bits == 32 {
            0xffff_ffffu32
        } else {
            (1u32 << num_of_bits) - 1
        };
        let mut num = 0u32;

        while num_of_bits >= 8 {
            if self.cnt >= self.data.len() {
                return Err(TrajectoryError::UnexpectedEof);
            }
            self.lastbyte = (self.lastbyte << 8) | (self.data[self.cnt] as u32);
            self.cnt += 1;
            num |= (self.lastbyte >> self.lastbits) << (num_of_bits - 8);
            num_of_bits -= 8;
        }

        if num_of_bits > 0 {
            if self.lastbits < num_of_bits {
                self.lastbits += 8;
                if self.cnt >= self.data.len() {
                    return Err(TrajectoryError::UnexpectedEof);
                }
                self.lastbyte = (self.lastbyte << 8) | (self.data[self.cnt] as u32);
                self.cnt += 1;
            }
            self.lastbits -= num_of_bits;
            num |= (self.lastbyte >> self.lastbits) & ((1u32 << num_of_bits) - 1);
        }

        Ok(num & mask)
    }

    fn decodeints(
        &mut self,
        num_of_ints: usize,
        mut num_of_bits: usize,
        sizes: &[u32],
        nums: &mut [i32],
    ) -> Result<(), TrajectoryError> {
        if num_of_ints == 0 || num_of_ints > sizes.len() || num_of_ints > nums.len() {
            return Err(TrajectoryError::MalformedData(
                "invalid num_of_ints in decodeints".into(),
            ));
        }
        if num_of_bits > 256 {
            return Err(TrajectoryError::MalformedData(format!(
                "decodeints bit count {num_of_bits} exceeds 256"
            )));
        }

        let mut bytes = [0u32; 32];
        let mut num_of_bytes = 0usize;

        while num_of_bits > 8 {
            bytes[num_of_bytes] = self.decodebits(8)?;
            num_of_bytes += 1;
            num_of_bits -= 8;
        }
        if num_of_bits > 0 {
            bytes[num_of_bytes] = self.decodebits(num_of_bits)?;
            num_of_bytes += 1;
        }

        for i in (1..num_of_ints).rev() {
            let size = sizes[i] as u64;
            if size == 0 {
                return Err(TrajectoryError::MalformedData(
                    "zero size encountered in decodeints".into(),
                ));
            }
            let mut num = 0u64;
            for j in (0..num_of_bytes).rev() {
                num = (num << 8) | (bytes[j] as u64 & 0xff);
                let p = num / size;
                bytes[j] = p as u32;
                num -= p * size;
            }
            nums[i] = num as i32;
        }

        nums[0] = (bytes[0] | (bytes[1] << 8) | (bytes[2] << 16) | (bytes[3] << 24)) as i32;

        Ok(())
    }
}

/// 轨迹帧元数据索引项（仅记录文件偏移与头信息，不占坐标内存）
#[derive(Debug, Clone, Copy)]
pub struct FrameIndexEntry {
    pub byte_offset: u64,
    pub step: i32,
    pub time_ps: f64,
    pub natoms: usize,
    /// 该帧坐标区前是否包含标准 GROMACS XDR `lsize` (i32) 字段
    pub has_lsize_prefix: bool,
}

/// GROMACS XTC 压缩轨迹读取器（F6-01 / P5-02 契约实现）
pub struct XtcReader<R> {
    reader: R,
    index: Vec<FrameIndexEntry>,
    atom_count: usize,
    title: String,
}

const XTC_IDX_MAGIC: &[u8; 8] = b"MNXTCIDX";
const XTC_IDX_VERSION: u32 = 1;
const XTC_IDX_HEADER_LEN: usize = 44;
const XTC_IDX_ENTRY_LEN: usize = 29;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn sidecar_index_path(xtc_path: &Path) -> std::path::PathBuf {
    let mut os = xtc_path.as_os_str().to_os_string();
    os.push(".idx");
    std::path::PathBuf::from(os)
}

fn file_fingerprint(file: &File) -> Option<(u64, u64)> {
    let meta = file.metadata().ok()?;
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((len, mtime))
}

fn load_sidecar_index(idx_path: &Path, expected_len: u64, expected_mtime: u64) -> Option<Vec<FrameIndexEntry>> {
    let data = std::fs::read(idx_path).ok()?;
    if data.len() < XTC_IDX_HEADER_LEN {
        return None;
    }
    if &data[0..8] != XTC_IDX_MAGIC {
        return None;
    }
    let ver = u32::from_le_bytes(data[8..12].try_into().ok()?);
    let len = u64::from_le_bytes(data[12..20].try_into().ok()?);
    let mtime = u64::from_le_bytes(data[20..28].try_into().ok()?);
    let count = u64::from_le_bytes(data[28..36].try_into().ok()?) as usize;
    let stored_hash = u64::from_le_bytes(data[36..44].try_into().ok()?);
    if ver != XTC_IDX_VERSION || len != expected_len || mtime != expected_mtime {
        return None;
    }
    let payload_len = count.checked_mul(XTC_IDX_ENTRY_LEN)?;
    if data.len() != XTC_IDX_HEADER_LEN + payload_len {
        return None;
    }
    let payload = &data[44..];
    if fnv1a_64(payload) != stored_hash {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for chunk in payload.as_chunks::<XTC_IDX_ENTRY_LEN>().0 {
        let byte_offset = u64::from_le_bytes(chunk[0..8].try_into().ok()?);
        let step = i32::from_le_bytes(chunk[8..12].try_into().ok()?);
        let time_ps = f64::from_le_bytes(chunk[12..20].try_into().ok()?);
        let natoms = u64::from_le_bytes(chunk[20..28].try_into().ok()?) as usize;
        let has_lsize_prefix = chunk[28] != 0;
        if byte_offset >= expected_len || !time_ps.is_finite() {
            return None;
        }
        out.push(FrameIndexEntry {
            byte_offset,
            step,
            time_ps,
            natoms,
            has_lsize_prefix,
        });
    }
    Some(out)
}

fn save_sidecar_index(
    idx_path: &Path,
    file_len: u64,
    mtime_secs: u64,
    entries: &[FrameIndexEntry],
) {
    let mut payload = Vec::with_capacity(entries.len() * XTC_IDX_ENTRY_LEN);
    for e in entries {
        payload.extend_from_slice(&e.byte_offset.to_le_bytes());
        payload.extend_from_slice(&e.step.to_le_bytes());
        payload.extend_from_slice(&e.time_ps.to_le_bytes());
        payload.extend_from_slice(&(e.natoms as u64).to_le_bytes());
        payload.push(u8::from(e.has_lsize_prefix));
    }
    let hash = fnv1a_64(&payload);
    let mut buf = Vec::with_capacity(44 + payload.len());
    buf.extend_from_slice(XTC_IDX_MAGIC);
    buf.extend_from_slice(&XTC_IDX_VERSION.to_le_bytes());
    buf.extend_from_slice(&file_len.to_le_bytes());
    buf.extend_from_slice(&mtime_secs.to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    buf.extend_from_slice(&hash.to_le_bytes());
    buf.extend_from_slice(&payload);

    let tmp_path = {
        let mut os = idx_path.as_os_str().to_os_string();
        os.push(".tmp");
        std::path::PathBuf::from(os)
    };
    if std::fs::write(&tmp_path, &buf).is_ok() {
        let _ = std::fs::rename(&tmp_path, idx_path);
    }
}

impl XtcReader<BufReader<File>> {
    /// 打开文件并优先复用经过校验的磁盘侧车偏移索引 `<file>.idx`（失效/损坏自动回退全量扫描）。
    pub fn open(path: &Path) -> Result<Self, TrajectoryError> {
        let file = File::open(path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let fp = file_fingerprint(&file);
        let idx_path = sidecar_index_path(path);
        let mut reader = BufReader::new(file);

        let index = if let Some((file_len, mtime_secs)) = fp {
            if let Some(cached) = load_sidecar_index(&idx_path, file_len, mtime_secs) {
                cached
            } else {
                let scanned = Self::scan_index(&mut reader)?;
                save_sidecar_index(&idx_path, file_len, mtime_secs, &scanned);
                scanned
            }
        } else {
            Self::scan_index(&mut reader)?
        };
        let atom_count = index.first().map(|e| e.natoms).unwrap_or(0);
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("trajectory.xtc")
            .to_string();

        Ok(Self {
            reader,
            index,
            atom_count,
            title,
        })
    }
}

impl<R: Read + Seek> XtcReader<R> {
    /// 从任意实现了 Read + Seek 的流中构建读取器
    pub fn new(mut reader: R) -> Result<Self, TrajectoryError> {
        let index = Self::scan_index(&mut reader)?;
        let atom_count = index.first().map(|e| e.natoms).unwrap_or(0);
        Ok(Self {
            reader,
            index,
            atom_count,
            title: "stream.xtc".to_string(),
        })
    }

    /// 帧索引总数
    pub fn frame_count(&self) -> usize {
        self.index.len()
    }

    /// 原子数
    pub fn atom_count(&self) -> usize {
        self.atom_count
    }

    /// 扫描全文件生成帧偏移索引，严格验证长度、魔数、原子数一致性与截断边界
    fn scan_index(reader: &mut R) -> Result<Vec<FrameIndexEntry>, TrajectoryError> {
        let file_len = reader
            .seek(SeekFrom::End(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        let mut entries = Vec::new();
        let mut expected_natoms: Option<usize> = None;
        let mut frame_idx = 0usize;

        loop {
            let offset = reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            if offset >= file_len {
                break;
            }
            if file_len - offset < 16 {
                return Err(TrajectoryError::TruncatedFile {
                    expected_bytes: 16,
                    actual_bytes: (file_len - offset) as usize,
                });
            }

            let mut header_buf = [0u8; 16];
            reader
                .read_exact(&mut header_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let magic = i32::from_be_bytes([
                header_buf[0],
                header_buf[1],
                header_buf[2],
                header_buf[3],
            ]);
            if magic != XTC_MAGIC {
                if entries.is_empty() {
                    return Err(TrajectoryError::InvalidMagic(magic));
                } else {
                    return Err(TrajectoryError::MalformedData(format!(
                        "bad magic {magic} at offset {offset}"
                    )));
                }
            }

            let natoms_i32 = i32::from_be_bytes([
                header_buf[4],
                header_buf[5],
                header_buf[6],
                header_buf[7],
            ]);
            if natoms_i32 < 0 {
                return Err(TrajectoryError::MalformedData(format!(
                    "negative natoms {natoms_i32} at frame {frame_idx}"
                )));
            }
            let natoms = natoms_i32 as usize;
            let step = i32::from_be_bytes([
                header_buf[8],
                header_buf[9],
                header_buf[10],
                header_buf[11],
            ]);
            let time_ps = f32::from_be_bytes([
                header_buf[12],
                header_buf[13],
                header_buf[14],
                header_buf[15],
            ]) as f64;

            if let Some(exp) = expected_natoms {
                if natoms != exp {
                    return Err(TrajectoryError::AtomCountMismatch {
                        expected: exp,
                        got: natoms,
                        frame: frame_idx,
                    });
                }
            } else {
                expected_natoms = Some(natoms);
            }

            // 读 box (9 * 4 = 36 bytes)
            let mut box_buf = [0u8; 36];
            reader
                .read_exact(&mut box_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let after_box = reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            let remaining = file_len.saturating_sub(after_box);

            let has_lsize_prefix: bool;
            if natoms <= 9 {
                let raw_coords_bytes = (natoms as u64) * 12;
                // 判断是否存在标准 GROMACS XDR `lsize` (4 字节等于 natoms) 前缀：
                // 优先检查：前 4 字节 == natoms_i32 且 `4 + raw_coords_bytes` 之后到达 EOF 或下一帧魔数 1995
                let mut detected_lsize = false;
                if remaining >= 4 + raw_coords_bytes {
                    let mut peek = [0u8; 4];
                    reader
                        .read_exact(&mut peek)
                        .map_err(|_| TrajectoryError::UnexpectedEof)?;
                    let maybe_lsize = i32::from_be_bytes(peek);
                    if maybe_lsize == natoms_i32 {
                        let next_frame_pos = after_box + 4 + raw_coords_bytes;
                        if next_frame_pos == file_len {
                            detected_lsize = true;
                        } else if next_frame_pos + 4 <= file_len {
                            reader
                                .seek(SeekFrom::Start(next_frame_pos))
                                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
                            let mut next_magic = [0u8; 4];
                            reader
                                .read_exact(&mut next_magic)
                                .map_err(|_| TrajectoryError::UnexpectedEof)?;
                            if i32::from_be_bytes(next_magic) == XTC_MAGIC {
                                detected_lsize = true;
                            }
                        }
                    }
                    reader
                        .seek(SeekFrom::Start(after_box))
                        .map_err(|e| TrajectoryError::Io(e.to_string()))?;
                }
                has_lsize_prefix = detected_lsize;
                let skip = if has_lsize_prefix {
                    4 + raw_coords_bytes
                } else {
                    raw_coords_bytes
                };
                if remaining < skip {
                    return Err(TrajectoryError::TruncatedFile {
                        expected_bytes: skip as usize,
                        actual_bytes: remaining as usize,
                    });
                }
                reader
                    .seek(SeekFrom::Start(after_box + skip))
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            } else {
                // 压缩分支 (natoms > 9)：标准 GROMACS 含 4 字节 lsize (= natoms)，再跟 36 字节压缩头
                if remaining < 36 {
                    return Err(TrajectoryError::TruncatedFile {
                        expected_bytes: 36,
                        actual_bytes: remaining as usize,
                    });
                }
                let mut peek4 = [0u8; 4];
                reader
                    .read_exact(&mut peek4)
                    .map_err(|_| TrajectoryError::UnexpectedEof)?;
                let first_word = i32::from_be_bytes(peek4);
                has_lsize_prefix = first_word == natoms_i32 && remaining >= 40;
                if !has_lsize_prefix {
                    reader
                        .seek(SeekFrom::Start(after_box))
                        .map_err(|e| TrajectoryError::Io(e.to_string()))?;
                }

                let mut meta_buf = [0u8; 36]; // precision(4) + minint(12) + maxint(12) + smallidx(4) + sizebytes(4)
                reader
                    .read_exact(&mut meta_buf)
                    .map_err(|_| TrajectoryError::UnexpectedEof)?;
                let sizebytes_i32 = i32::from_be_bytes([
                    meta_buf[32],
                    meta_buf[33],
                    meta_buf[34],
                    meta_buf[35],
                ]);
                if sizebytes_i32 < 0 || (sizebytes_i32 as usize) > MAX_SAFE_XTC_FRAME_BYTES {
                    return Err(TrajectoryError::MalformedData(format!(
                        "invalid compressed sizebytes {sizebytes_i32} at frame {frame_idx}"
                    )));
                }
                let sizebytes = sizebytes_i32 as usize;
                let padded_size = (sizebytes + 3) & !3;
                let pos_before_stream = reader
                    .stream_position()
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?;
                let avail = file_len.saturating_sub(pos_before_stream);
                if (padded_size as u64) > avail {
                    return Err(TrajectoryError::TruncatedFile {
                        expected_bytes: padded_size,
                        actual_bytes: avail as usize,
                    });
                }
                reader
                    .seek(SeekFrom::Start(pos_before_stream + padded_size as u64))
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            }

            entries.push(FrameIndexEntry {
                byte_offset: offset,
                step,
                time_ps,
                natoms,
                has_lsize_prefix,
            });
            frame_idx += 1;
        }

        if entries.is_empty() {
            return Err(TrajectoryError::UnexpectedEof);
        }

        Ok(entries)
    }

    /// 读取并解码单个 XTC 帧（F6-01 / P5-02 契约方法，坐标自动 nm -> Å）
    pub fn read_frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        if index >= self.index.len() {
            return Err(TrajectoryError::FrameOutOfBounds {
                index,
                total: self.index.len(),
            });
        }

        let entry = self.index[index];
        self.reader
            .seek(SeekFrom::Start(entry.byte_offset))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        // 读头部 (16 bytes)
        let mut header_buf = [0u8; 16];
        self.reader
            .read_exact(&mut header_buf)
            .map_err(|_| TrajectoryError::UnexpectedEof)?;
        let natoms_i32 = i32::from_be_bytes([
            header_buf[4],
            header_buf[5],
            header_buf[6],
            header_buf[7],
        ]);
        if natoms_i32 < 0 {
            return Err(TrajectoryError::MalformedData(format!(
                "negative natoms {natoms_i32}"
            )));
        }
        let natoms = natoms_i32 as usize;
        let step = i32::from_be_bytes([
            header_buf[8],
            header_buf[9],
            header_buf[10],
            header_buf[11],
        ]);
        let time_ps = f32::from_be_bytes([
            header_buf[12],
            header_buf[13],
            header_buf[14],
            header_buf[15],
        ]) as f64;

        // 读 9 个 float 的晶胞盒（nm 转 Å）
        let mut box_buf = [0u8; 36];
        self.reader
            .read_exact(&mut box_buf)
            .map_err(|_| TrajectoryError::UnexpectedEof)?;
        let mut box_nm = [0.0f64; 9];
        for (i, slot) in box_nm.iter_mut().enumerate() {
            let b = i * 4;
            *slot = f32::from_be_bytes([box_buf[b], box_buf[b + 1], box_buf[b + 2], box_buf[b + 3]])
                as f64;
        }
        // XTC box 是 3x3 行优先 [v1x, v1y, v1z, v2x, v2y, v2z, v3x, v3y, v3z]，
        // 转换为 GRO 约定顺序 [v1x, v2y, v3z, v1y, v1z, v2x, v2z, v3x, v3y]
        let gro_box_nm = [
            box_nm[0], box_nm[4], box_nm[8], box_nm[1], box_nm[2], box_nm[3], box_nm[5], box_nm[6],
            box_nm[7],
        ];
        let cell = UnitCell::from_gro_box_nm(&gro_box_nm);

        if entry.has_lsize_prefix {
            let mut lsize_buf = [0u8; 4];
            self.reader
                .read_exact(&mut lsize_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            let lsize = i32::from_be_bytes(lsize_buf);
            if lsize != natoms_i32 {
                return Err(TrajectoryError::AtomCountMismatch {
                    expected: natoms,
                    got: lsize.max(0) as usize,
                    frame: index,
                });
            }
        }

        // 读取并解码坐标
        let mut positions = Vec::with_capacity(natoms);

        if natoms == 0 {
            return Ok(TrajectoryFrame::new(step, time_ps, positions, cell));
        }

        if natoms <= 9 {
            let mut coord_buf = vec![0u8; natoms * 3 * 4];
            self.reader
                .read_exact(&mut coord_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            for i in 0..natoms {
                let b = i * 12;
                let x = f32::from_be_bytes([
                    coord_buf[b],
                    coord_buf[b + 1],
                    coord_buf[b + 2],
                    coord_buf[b + 3],
                ]) * 10.0;
                let y = f32::from_be_bytes([
                    coord_buf[b + 4],
                    coord_buf[b + 5],
                    coord_buf[b + 6],
                    coord_buf[b + 7],
                ]) * 10.0;
                let z = f32::from_be_bytes([
                    coord_buf[b + 8],
                    coord_buf[b + 9],
                    coord_buf[b + 10],
                    coord_buf[b + 11],
                ]) * 10.0;
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Err(TrajectoryError::MalformedData(format!(
                        "non-finite uncompressed coordinate at atom {i}"
                    )));
                }
                positions.push([x, y, z]);
            }
        } else {
            let mut meta_buf = [0u8; 36];
            self.reader
                .read_exact(&mut meta_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let precision = f32::from_be_bytes([
                meta_buf[0],
                meta_buf[1],
                meta_buf[2],
                meta_buf[3],
            ]);
            if precision <= 0.0 || !precision.is_finite() {
                return Err(TrajectoryError::MalformedData(format!(
                    "invalid precision {precision}"
                )));
            }
            let inv_precision = 1.0f64 / (precision as f64);

            let minint = [
                i32::from_be_bytes([meta_buf[4], meta_buf[5], meta_buf[6], meta_buf[7]]),
                i32::from_be_bytes([meta_buf[8], meta_buf[9], meta_buf[10], meta_buf[11]]),
                i32::from_be_bytes([meta_buf[12], meta_buf[13], meta_buf[14], meta_buf[15]]),
            ];
            let maxint = [
                i32::from_be_bytes([meta_buf[16], meta_buf[17], meta_buf[18], meta_buf[19]]),
                i32::from_be_bytes([meta_buf[20], meta_buf[21], meta_buf[22], meta_buf[23]]),
                i32::from_be_bytes([meta_buf[24], meta_buf[25], meta_buf[26], meta_buf[27]]),
            ];
            let smallidx_i32 =
                i32::from_be_bytes([meta_buf[28], meta_buf[29], meta_buf[30], meta_buf[31]]);
            let sizebytes_i32 =
                i32::from_be_bytes([meta_buf[32], meta_buf[33], meta_buf[34], meta_buf[35]]);

            if smallidx_i32 < 0 || (smallidx_i32 as usize) >= LASTIDX {
                return Err(TrajectoryError::MalformedData(format!(
                    "invalid smallidx {smallidx_i32}"
                )));
            }
            if sizebytes_i32 < 0 || (sizebytes_i32 as usize) > MAX_SAFE_XTC_FRAME_BYTES {
                return Err(TrajectoryError::MalformedData(format!(
                    "invalid sizebytes {sizebytes_i32}"
                )));
            }

            let mut sizeint = [0u32; 3];
            for k in 0..3 {
                if maxint[k] < minint[k] {
                    return Err(TrajectoryError::MalformedData(format!(
                        "maxint[{k}]={} < minint[{k}]={}",
                        maxint[k], minint[k]
                    )));
                }
                let span = (maxint[k] as i64) - (minint[k] as i64) + 1;
                if span <= 0 || span > (u32::MAX as i64) {
                    return Err(TrajectoryError::MalformedData(format!(
                        "axis {k} integer span {span} out of u32 range"
                    )));
                }
                sizeint[k] = span as u32;
            }

            let sizebytes = sizebytes_i32 as usize;
            let padded_size = (sizebytes + 3) & !3;
            let mut comp_buf = vec![0u8; padded_size];
            self.reader
                .read_exact(&mut comp_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let raw_stream = &comp_buf[0..sizebytes];

            let (bitsize, bitsizeint) = if (sizeint[0] | sizeint[1] | sizeint[2]) > 0x00ff_ffff {
                (
                    0,
                    [
                        sizeofint(sizeint[0]),
                        sizeofint(sizeint[1]),
                        sizeofint(sizeint[2]),
                    ],
                )
            } else {
                (sizeofints(&sizeint), [0, 0, 0])
            };

            let mut smallidx = (smallidx_i32 as usize).clamp(FIRSTIDX, LASTIDX - 1);
            let mut smallnum = (MAGICINTS[smallidx] / 2) as i32;
            let mut smaller = if smallidx > FIRSTIDX {
                (MAGICINTS[smallidx - 1] / 2) as i32
            } else {
                0
            };
            let mut sizesmall = [MAGICINTS[smallidx]; 3];

            let mut stream = BitStreamReader::new(raw_stream);
            let mut thiscoord = [0i32; 3];

            let push_int_coord = |out: &mut Vec<[f32; 3]>, c: [i32; 3]| {
                out.push([
                    (c[0] as f64 * inv_precision * 10.0) as f32,
                    (c[1] as f64 * inv_precision * 10.0) as f32,
                    (c[2] as f64 * inv_precision * 10.0) as f32,
                ]);
            };

            // 严格按照 GROMACS xdrfile_xtc.c xdr3dfcoord 解码顺序：
            // 1. 先解码基准坐标 thiscoord (+ minint) 并保存为 prevcoord
            // 2. 再读取 1-bit flag；若 flag==1 则读取 5-bit (run, is_smaller)
            // 3. 若 run > 0 则解码 run/3 个小增量原子（k==0 时按规范交换首尾输出），否则输出基准原子
            let mut atom_i = 0usize;
            while atom_i < natoms {
                if bitsize == 0 {
                    thiscoord[0] = stream.decodebits(bitsizeint[0])? as i32;
                    thiscoord[1] = stream.decodebits(bitsizeint[1])? as i32;
                    thiscoord[2] = stream.decodebits(bitsizeint[2])? as i32;
                } else {
                    stream.decodeints(3, bitsize, &sizeint, &mut thiscoord)?;
                }
                atom_i += 1;
                thiscoord[0] = thiscoord[0].wrapping_add(minint[0]);
                thiscoord[1] = thiscoord[1].wrapping_add(minint[1]);
                thiscoord[2] = thiscoord[2].wrapping_add(minint[2]);
                let mut prevcoord = thiscoord;

                let flag = stream.decodebits(1)?;
                let mut is_smaller = 0i32;
                let mut run = 0usize;
                if flag == 1 {
                    let r = stream.decodebits(5)? as usize;
                    is_smaller = (r % 3) as i32;
                    run = r - (is_smaller as usize);
                    is_smaller -= 1;
                }

                if run > 0 {
                    let mut k = 0usize;
                    while k < run {
                        if atom_i >= natoms {
                            return Err(TrajectoryError::MalformedData(format!(
                                "compressed XTC run overflowed natoms={natoms}"
                            )));
                        }
                        stream.decodeints(3, smallidx, &sizesmall, &mut thiscoord)?;
                        atom_i += 1;
                        thiscoord[0] = thiscoord[0]
                            .wrapping_add(prevcoord[0])
                            .wrapping_sub(smallnum);
                        thiscoord[1] = thiscoord[1]
                            .wrapping_add(prevcoord[1])
                            .wrapping_sub(smallnum);
                        thiscoord[2] = thiscoord[2]
                            .wrapping_add(prevcoord[2])
                            .wrapping_sub(smallnum);

                        if k == 0 {
                            std::mem::swap(&mut thiscoord, &mut prevcoord);
                            push_int_coord(&mut positions, prevcoord);
                        } else {
                            prevcoord = thiscoord;
                        }
                        push_int_coord(&mut positions, thiscoord);
                        k += 3;
                    }
                } else {
                    push_int_coord(&mut positions, thiscoord);
                }

                if is_smaller != 0 {
                    let new_idx = (smallidx as i32 + is_smaller)
                        .clamp(FIRSTIDX as i32, (LASTIDX - 1) as i32)
                        as usize;
                    smallidx = new_idx;
                    if is_smaller < 0 {
                        smallnum = smaller;
                        smaller = if smallidx > FIRSTIDX {
                            (MAGICINTS[smallidx - 1] / 2) as i32
                        } else {
                            0
                        };
                    } else {
                        smaller = smallnum;
                        smallnum = (MAGICINTS[smallidx] / 2) as i32;
                    }
                    sizesmall = [MAGICINTS[smallidx]; 3];
                }
            }
        }

        if positions.len() != natoms {
            return Err(TrajectoryError::MalformedData(format!(
                "decoded {} atoms != header natoms {natoms}",
                positions.len()
            )));
        }

        Ok(TrajectoryFrame::new(step, time_ps, positions, cell))
    }
}

impl<R: Read + Seek + Send> Trajectory for XtcReader<R> {
    fn frame_count(&self) -> usize {
        self.index.len()
    }

    fn atom_count(&self) -> usize {
        self.atom_count
    }

    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        self.read_frame(index)
    }

    fn title(&self) -> &str {
        &self.title
    }
}

/// 纯 Rust XTC 未压缩帧构造器（保留 F6-01 兼容签名）
pub fn write_xtc_uncompressed_frame(
    buf: &mut Vec<u8>,
    step: i32,
    time_ps: f32,
    box_nm: &[f32; 9],
    coords_nm: &[[f32; 3]],
) {
    let natoms = coords_nm.len() as i32;
    buf.extend_from_slice(&XTC_MAGIC.to_be_bytes());
    buf.extend_from_slice(&natoms.to_be_bytes());
    buf.extend_from_slice(&step.to_be_bytes());
    buf.extend_from_slice(&time_ps.to_be_bytes());
    for b in box_nm {
        buf.extend_from_slice(&b.to_be_bytes());
    }
    for coord in coords_nm {
        buf.extend_from_slice(&coord[0].to_be_bytes());
        buf.extend_from_slice(&coord[1].to_be_bytes());
        buf.extend_from_slice(&coord[2].to_be_bytes());
    }
}

#[cfg(test)]
mod p5_02_tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use std::io::Cursor;
    use std::path::PathBuf;

    fn fixture_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("tests/fixtures/trajectory")
    }

    #[test]
    fn verify_p5_02_compressed_and_uncompressed_boundaries_0_9_10_11_vs_independent_oracle() {
        let dir = fixture_dir();
        let ref_path = dir.join("golden_reference.json");
        let ref_text = std::fs::read_to_string(&ref_path)
            .expect("independent golden_reference.json must exist in tests/fixtures/trajectory/");
        let ref_json: serde_json::Value =
            serde_json::from_str(&ref_text).expect("parse golden_reference.json");

        let cases = ref_json["cases"].as_array().expect("cases array");
        assert!(
            cases.len() >= 4,
            "must cover 0, 9, 10, 11 atom boundary cases"
        );

        let mut saw_0 = false;
        let mut saw_9 = false;
        let mut saw_10 = false;
        let mut saw_11 = false;
        let mut rendered_mol: Option<Molecule> = None;

        for case in cases {
            let file_name = case["file"].as_str().unwrap();
            let natoms = case["natoms"].as_u64().unwrap() as usize;
            let precision = case["precision"].as_f64().unwrap();
            let frames_ref = case["frames"].as_array().unwrap();
            assert!(
                frames_ref.len() >= 3,
                "{file_name}: must have >= 3 golden frames"
            );

            match natoms {
                0 => saw_0 = true,
                9 => saw_9 = true,
                10 => saw_10 = true,
                11 => saw_11 = true,
                _ => {}
            }

            let xtc_path = dir.join(file_name);
            let mut reader = XtcReader::open(&xtc_path)
                .unwrap_or_else(|e| panic!("XtcReader::open({file_name}) failed: {e}"));
            assert_eq!(reader.frame_count(), frames_ref.len());
            assert_eq!(reader.atom_count(), natoms);

            // XTC 精度最大量化误差上界：nm 下为 0.5 / precision，转 Å 后为 5.0 / precision
            let max_err_angstrom = if natoms > 9 {
                (5.0 / precision) + 1e-3
            } else {
                1e-3
            };

            for (fi, fref) in frames_ref.iter().enumerate() {
                let frame = reader
                    .read_frame(fi)
                    .unwrap_or_else(|e| panic!("read_frame({fi}) on {file_name} failed: {e}"));
                assert_eq!(frame.step, fref["step"].as_i64().unwrap() as i32);
                assert!(
                    (frame.time_ps - fref["time_ps"].as_f64().unwrap()).abs() < 1e-4,
                    "{file_name} frame {fi} time mismatch"
                );
                let coords_ref = fref["coords_angstrom"].as_array().unwrap();
                assert_eq!(frame.positions.len(), coords_ref.len());

                for (ai, cref) in coords_ref.iter().enumerate() {
                    let expected = [
                        cref[0].as_f64().unwrap(),
                        cref[1].as_f64().unwrap(),
                        cref[2].as_f64().unwrap(),
                    ];
                    let got = frame.positions[ai];
                    for k in 0..3 {
                        let err = ((got[k] as f64) - expected[k]).abs();
                        assert!(
                            err <= max_err_angstrom,
                            "{file_name} frame {fi} atom {ai} axis {k}: got {}, expected {}, err={err} > bound {max_err_angstrom}",
                            got[k],
                            expected[k]
                        );
                    }
                }

                if natoms == 11 && fi == 0 {
                    let mut mol = Molecule::new();
                    for (idx, p) in frame.positions.iter().enumerate() {
                        mol.atoms
                            .push(
                                PositionAngstrom([p[0] as f64, p[1] as f64, p[2] as f64]),
                                ElementIndex(if idx % 3 == 0 { 8 } else { 6 }),
                                0,
                                0,
                                0,
                            )
                            .unwrap();
                    }
                    rendered_mol = Some(mol);
                }
            }
        }

        assert!(saw_0 && saw_9 && saw_10 && saw_11);

        // 真实 GPU 渲染解码后的 11-atom 压缩 XTC 轨迹帧（960x540）用于 P5-02 视觉证据
        if let (Some(mol), Ok(ctx)) = (
            rendered_mol,
            molnova_render::context::RenderContext::probe_headless(),
        ) {
            let scene = molnova_render::upload::GpuScene::upload(&ctx.device, &ctx.queue, &mol)
                .expect("upload decoded XTC frame");
            let mut renderer = molnova_render::renderer::SceneRenderer::new(&ctx);
            renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
            let out_png = std::env::temp_dir().join("molnova_p5_02_scene.png");
            let _ = renderer
                .render_scene_offscreen(&ctx, &scene, (960, 540), Some(&out_png))
                .expect("render decoded XTC frame offscreen");
            assert!(out_png.is_file());
        }
    }

    #[test]
    fn verify_p5_02_truncated_and_corrupt_bitstream_never_panic() {
        let dir = fixture_dir();
        let valid_11 = std::fs::read(dir.join("golden_11atoms_4frames.xtc")).unwrap();

        // 1. 截断任意前缀长度：均必须返回 Err 或合法前缀帧，绝不 panic
        for &cut in &[0usize, 1, 7, 16, 51, 52, 60, 88, 95] {
            if cut < valid_11.len() {
                let res = XtcReader::new(Cursor::new(&valid_11[..cut]));
                assert!(res.is_err(), "truncated length {cut} must return Err");
            }
        }

        // 2. 负 natoms、负 sizebytes、超大 sizebytes、precision=0、maxint<minint、截断比特流均返回 Err 无 panic
        let mut neg_natoms = valid_11.clone();
        neg_natoms[4..8].copy_from_slice(&(-5i32).to_be_bytes());
        assert!(XtcReader::new(Cursor::new(neg_natoms)).is_err());

        let mut bad_precision = valid_11.clone();
        // header(16) + box(36) + lsize(4) = 56 -> precision at 56..60
        bad_precision[56..60].copy_from_slice(&0.0f32.to_be_bytes());
        if let Ok(mut r) = XtcReader::new(Cursor::new(bad_precision)) {
            assert!(r.read_frame(0).is_err());
        }

        let mut inverted_minmax = valid_11.clone();
        // minint[0] at 60..64, maxint[0] at 72..76
        inverted_minmax[60..64].copy_from_slice(&5000i32.to_be_bytes());
        inverted_minmax[72..76].copy_from_slice(&(-5000i32).to_be_bytes());
        if let Ok(mut r) = XtcReader::new(Cursor::new(inverted_minmax)) {
            assert!(r.read_frame(0).is_err());
        }

        let mut huge_sizebytes = valid_11.clone();
        // sizebytes at 88..92
        huge_sizebytes[88..92].copy_from_slice(&(i32::MAX).to_be_bytes());
        assert!(XtcReader::new(Cursor::new(huge_sizebytes)).is_err());

        // 截断压缩比特流本身（sizebytes 设为 1 字节但 natoms=11）：read_frame 必须返回 UnexpectedEof/Err 无 panic
        let mut short_stream = valid_11[..96].to_vec();
        short_stream[88..92].copy_from_slice(&1i32.to_be_bytes());
        short_stream[92..96].copy_from_slice(&[0xFF, 0x00, 0x00, 0x00]);
        let mut r_short = XtcReader::new(Cursor::new(short_stream)).expect("header ok");
        assert!(r_short.read_frame(0).is_err());
    }

    #[test]
    fn xtc_sidecar_index_cache_roundtrip_and_corruption_fallback() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/trajectory/golden_mda_libxdrfile_20atoms_4frames.xtc");
        let dir = tempfile::tempdir().expect("tempdir");
        let xtc_path = dir.path().join("sample.xtc");
        let idx_path = sidecar_index_path(&xtc_path);
        std::fs::copy(&fixture, &xtc_path).expect("copy golden xtc");

        // 1. First open scans & persists valid sidecar `.idx`
        let mut r1 = XtcReader::open(&xtc_path).expect("first open");
        assert_eq!(r1.frame_count(), 4);
        assert!(idx_path.is_file(), "sidecar index should be written");
        let f1 = r1.read_frame(1).expect("read frame 1");

        // 2. Second open reuses sidecar `.idx`
        let mut r2 = XtcReader::open(&xtc_path).expect("cached open");
        assert_eq!(r2.frame_count(), 4);
        let f1_cached = r2.read_frame(1).expect("cached read frame 1");
        assert!((f1_cached.time_ps - f1.time_ps).abs() < 1e-6);
        assert_eq!(f1_cached.positions.len(), 20);

        // 3. Corrupt sidecar bytes -> transparent fallback to full scan (never fails!)
        let mut corrupt = std::fs::read(&idx_path).expect("read idx");
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xFF;
        std::fs::write(&idx_path, &corrupt).expect("corrupt idx");
        let mut r3 = XtcReader::open(&xtc_path).expect("fallback open after corrupt idx");
        assert_eq!(r3.frame_count(), 4);
        assert!((r3.read_frame(1).expect("f1").time_ps - f1.time_ps).abs() < 1e-6);
    }
}
