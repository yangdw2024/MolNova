//! XTC — GROMACS XTC 压缩轨迹流式解析器与帧索引系统
//!
//! 规范要求：
//! - 纯 Rust 实现 XDR Big-Endian 解码与 GROMACS 坐标解压缩算法
//! - 不在内存全量加载所有帧，预先建立轻量级帧偏移索引 (byte offset index)
//! - 严格校验 Magic 1995、原子数一致性、文件截断与边界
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
        while tmp != 0 {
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

/// BitStream 解包器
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
        let mask = if num_of_bits >= 32 {
            0xffffffff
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
        let mut bytes = [0i32; 32];
        let mut num_of_bytes = 0;

        while num_of_bits > 8 {
            bytes[num_of_bytes] = self.decodebits(8)? as i32;
            num_of_bytes += 1;
            num_of_bits -= 8;
        }
        if num_of_bits > 0 {
            bytes[num_of_bytes] = self.decodebits(num_of_bits)? as i32;
            num_of_bytes += 1;
        }

        for i in (1..num_of_ints).rev() {
            let size = sizes[i] as i64;
            if size == 0 {
                return Err(TrajectoryError::MalformedData(
                    "zero size encountered in decodeints".into(),
                ));
            }
            let mut num = 0i64;
            for j in (0..num_of_bytes).rev() {
                num = (num << 8) | (bytes[j] as i64 & 0xff);
                let p = num / size;
                bytes[j] = p as i32;
                num -= p * size;
            }
            nums[i] = num as i32;
        }

        nums[0] = bytes[0]
            | ((bytes[1] as u32) << 8) as i32
            | ((bytes[2] as u32) << 16) as i32
            | ((bytes[3] as u32) << 24) as i32;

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
}

/// GROMACS XTC 压缩轨迹读取器（F6-01 / P5-02 契约实现）
pub struct XtcReader<R> {
    reader: R,
    index: Vec<FrameIndexEntry>,
    atom_count: usize,
    title: String,
}

impl XtcReader<BufReader<File>> {
    /// 打开文件并扫描构建帧索引（F6-01 契约函数）
    pub fn open(path: &Path) -> Result<Self, TrajectoryError> {
        let file = File::open(path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let mut reader = BufReader::new(file);
        let index = Self::scan_index(&mut reader)?;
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

    /// 扫描全文件生成帧偏移索引
    fn scan_index(reader: &mut R) -> Result<Vec<FrameIndexEntry>, TrajectoryError> {
        let mut entries = Vec::new();
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        let mut expected_natoms: Option<usize> = None;
        let mut frame_idx = 0;

        loop {
            let offset = reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;

            let mut header_buf = [0u8; 16];
            match reader.read_exact(&mut header_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    break;
                }
                Err(e) => return Err(TrajectoryError::Io(e.to_string())),
            }

            let magic = i32::from_be_bytes(header_buf[0..4].try_into().unwrap());
            if magic != XTC_MAGIC {
                if entries.is_empty() {
                    return Err(TrajectoryError::InvalidMagic(magic));
                } else {
                    return Err(TrajectoryError::MalformedData(format!(
                        "bad magic {magic} at offset {offset}"
                    )));
                }
            }

            let natoms = i32::from_be_bytes(header_buf[4..8].try_into().unwrap()) as usize;
            let step = i32::from_be_bytes(header_buf[8..12].try_into().unwrap());
            let time_ps = f32::from_be_bytes(header_buf[12..16].try_into().unwrap()) as f64;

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

            // 跳过 box (9 * 4 = 36 bytes)
            let mut box_buf = [0u8; 36];
            reader
                .read_exact(&mut box_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            // 跳过坐标区
            if natoms <= 9 {
                let skip = (natoms * 3 * 4) as i64;
                reader
                    .seek(SeekFrom::Current(skip))
                    .map_err(|_| TrajectoryError::UnexpectedEof)?;
            } else {
                let mut meta_buf = [0u8; 36]; // precision(4) + minint(12) + maxint(12) + smallidx(4) + sizebytes(4)
                reader
                    .read_exact(&mut meta_buf)
                    .map_err(|_| TrajectoryError::UnexpectedEof)?;
                let sizebytes = i32::from_be_bytes(meta_buf[32..36].try_into().unwrap()) as usize;
                let padded_size = (sizebytes + 3) & !3;
                reader
                    .seek(SeekFrom::Current(padded_size as i64))
                    .map_err(|_| TrajectoryError::UnexpectedEof)?;
            }

            entries.push(FrameIndexEntry {
                byte_offset: offset,
                step,
                time_ps,
                natoms,
            });
            frame_idx += 1;
        }

        if entries.is_empty() {
            return Err(TrajectoryError::UnexpectedEof);
        }

        Ok(entries)
    }

    /// 读取单个帧数据（F6-01 契约方法）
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

        // 读头部
        let mut header_buf = [0u8; 16];
        self.reader
            .read_exact(&mut header_buf)
            .map_err(|_| TrajectoryError::UnexpectedEof)?;
        let natoms = i32::from_be_bytes(header_buf[4..8].try_into().unwrap()) as usize;
        let step = i32::from_be_bytes(header_buf[8..12].try_into().unwrap());
        let time_ps = f32::from_be_bytes(header_buf[12..16].try_into().unwrap()) as f64;

        // 读 9 个 float 的晶胞盒（nm 转 Å）
        let mut box_buf = [0u8; 36];
        self.reader
            .read_exact(&mut box_buf)
            .map_err(|_| TrajectoryError::UnexpectedEof)?;
        let mut box_nm = [0.0f64; 9];
        for i in 0..9 {
            box_nm[i] = f32::from_be_bytes(box_buf[i * 4..(i + 1) * 4].try_into().unwrap()) as f64;
        }
        let cell = UnitCell::from_gro_box_nm(&box_nm);

        // 读取坐标
        let mut positions = Vec::with_capacity(natoms);

        if natoms <= 9 {
            let mut coord_buf = vec![0u8; natoms * 3 * 4];
            self.reader
                .read_exact(&mut coord_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            for i in 0..natoms {
                let x =
                    f32::from_be_bytes(coord_buf[i * 12..i * 12 + 4].try_into().unwrap()) * 10.0;
                let y = f32::from_be_bytes(coord_buf[i * 12 + 4..i * 12 + 8].try_into().unwrap())
                    * 10.0;
                let z = f32::from_be_bytes(coord_buf[i * 12 + 8..i * 12 + 12].try_into().unwrap())
                    * 10.0;
                positions.push([x, y, z]);
            }
        } else {
            let mut meta_buf = [0u8; 36];
            self.reader
                .read_exact(&mut meta_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let precision = f32::from_be_bytes(meta_buf[0..4].try_into().unwrap());
            if precision <= 0.0 || !precision.is_finite() {
                return Err(TrajectoryError::MalformedData(format!(
                    "invalid precision {precision}"
                )));
            }
            let inv_precision = 1.0 / precision;

            let minint = [
                i32::from_be_bytes(meta_buf[4..8].try_into().unwrap()),
                i32::from_be_bytes(meta_buf[8..12].try_into().unwrap()),
                i32::from_be_bytes(meta_buf[12..16].try_into().unwrap()),
            ];
            let maxint = [
                i32::from_be_bytes(meta_buf[16..20].try_into().unwrap()),
                i32::from_be_bytes(meta_buf[20..24].try_into().unwrap()),
                i32::from_be_bytes(meta_buf[24..28].try_into().unwrap()),
            ];
            let mut smallidx = i32::from_be_bytes(meta_buf[28..32].try_into().unwrap()) as usize;
            let sizebytes = i32::from_be_bytes(meta_buf[32..36].try_into().unwrap()) as usize;

            let padded_size = (sizebytes + 3) & !3;
            let mut comp_buf = vec![0u8; padded_size];
            self.reader
                .read_exact(&mut comp_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;

            let raw_stream = &comp_buf[0..sizebytes];

            let sizeint = [
                (maxint[0] - minint[0] + 1) as u32,
                (maxint[1] - minint[1] + 1) as u32,
                (maxint[2] - minint[2] + 1) as u32,
            ];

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

            smallidx = smallidx.clamp(FIRSTIDX, LASTIDX.saturating_sub(1));
            let mut smallnum = (MAGICINTS[smallidx] / 2) as i32;
            let mut smaller = if smallidx > FIRSTIDX {
                (MAGICINTS[smallidx - 1] / 2) as i32
            } else {
                0
            };
            let mut sizesmall = [MAGICINTS[smallidx]; 3];

            let mut stream = BitStreamReader::new(raw_stream);
            let mut prevcoord = [0i32; 3];
            let mut thiscoord = [0i32; 3];

            let mut atom_i = 0;
            while atom_i < natoms {
                let flag = stream.decodebits(1)?;
                let mut is_smaller = 0i32;
                let mut run = 0usize;

                if flag == 1 {
                    let r = stream.decodebits(5)? as usize;
                    is_smaller = (r % 3) as i32;
                    run = r - is_smaller as usize;
                    is_smaller -= 1;
                }

                if run > 0 {
                    let mut k = 0;
                    while k < run && atom_i < natoms {
                        stream.decodeints(3, smallidx, &sizesmall, &mut thiscoord)?;
                        atom_i += 1;
                        thiscoord[0] += prevcoord[0] - smallnum;
                        thiscoord[1] += prevcoord[1] - smallnum;
                        thiscoord[2] += prevcoord[2] - smallnum;

                        if k == 0 {
                            std::mem::swap(&mut thiscoord[0], &mut prevcoord[0]);
                            std::mem::swap(&mut thiscoord[1], &mut prevcoord[1]);
                            std::mem::swap(&mut thiscoord[2], &mut prevcoord[2]);

                            positions.push([
                                prevcoord[0] as f32 * inv_precision * 10.0,
                                prevcoord[1] as f32 * inv_precision * 10.0,
                                prevcoord[2] as f32 * inv_precision * 10.0,
                            ]);
                        } else {
                            prevcoord = thiscoord;
                            positions.push([
                                thiscoord[0] as f32 * inv_precision * 10.0,
                                thiscoord[1] as f32 * inv_precision * 10.0,
                                thiscoord[2] as f32 * inv_precision * 10.0,
                            ]);
                        }
                        k += 3;
                    }

                    let new_idx = (smallidx as i32 + is_smaller)
                        .clamp(FIRSTIDX as i32, (LASTIDX - 1) as i32)
                        as usize;
                    smallidx = new_idx;
                    if is_smaller < 0 {
                        smallnum = smaller;
                        if smallidx > FIRSTIDX {
                            smaller = (MAGICINTS[smallidx - 1] / 2) as i32;
                        } else {
                            smaller = 0;
                        }
                    } else if is_smaller > 0 {
                        smaller = smallnum;
                        smallnum = (MAGICINTS[smallidx] / 2) as i32;
                    }
                    sizesmall[0] = MAGICINTS[smallidx];
                    sizesmall[1] = MAGICINTS[smallidx];
                    sizesmall[2] = MAGICINTS[smallidx];
                } else {
                    if bitsize == 0 {
                        thiscoord[0] = stream.decodebits(bitsizeint[0])? as i32;
                        thiscoord[1] = stream.decodebits(bitsizeint[1])? as i32;
                        thiscoord[2] = stream.decodebits(bitsizeint[2])? as i32;
                    } else {
                        stream.decodeints(3, bitsize, &sizeint, &mut thiscoord)?;
                    }
                    atom_i += 1;
                    thiscoord[0] += minint[0];
                    thiscoord[1] += minint[1];
                    thiscoord[2] += minint[2];
                    prevcoord = thiscoord;

                    positions.push([
                        thiscoord[0] as f32 * inv_precision * 10.0,
                        thiscoord[1] as f32 * inv_precision * 10.0,
                        thiscoord[2] as f32 * inv_precision * 10.0,
                    ]);
                }
            }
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

/// 纯 Rust XTC 帧构造器（用于编写规范的无损/确定性 golden 测试夹具）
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
