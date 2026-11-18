//! Multi-frame GRO Trajectory — 多帧拼接 GRO 轨迹流式解析器
//!
//! 规范：
//! - 支持由多个 GRO 帧顺序拼接的多帧轨迹文件
//! - 扫描时建立轻量级字节偏移索引，随机访问直接 Seek，不在内存全量解帧
//! - 严格核验各帧原子数一致性、非法字符、坐标解析错误与截断异常
//! - 满足 F6-01 契约规范

use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use molnova_core::molecule::UnitCell;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// GRO 轨迹帧索引项
#[derive(Debug, Clone, Copy)]
pub struct GroFrameIndexEntry {
    pub byte_offset: u64,
    pub step: i32,
    pub time_ps: f64,
    pub natoms: usize,
}

/// 多帧 GRO 轨迹读取器
pub struct GroTrajectory<R> {
    reader: R,
    index: Vec<GroFrameIndexEntry>,
    atom_count: usize,
    title: String,
}

impl GroTrajectory<BufReader<File>> {
    /// 打开文件并扫描建立帧索引
    pub fn open(path: &Path) -> Result<Self, TrajectoryError> {
        let file = File::open(path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let mut reader = BufReader::new(file);
        let index = Self::scan_index(&mut reader)?;
        let atom_count = index.first().map(|e| e.natoms).unwrap_or(0);
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("trajectory.gro")
            .to_string();

        Ok(Self {
            reader,
            index,
            atom_count,
            title,
        })
    }
}

impl<R: Read + Seek> GroTrajectory<R> {
    /// 从任意 Read + Seek 流中构建
    pub fn new(mut reader: R) -> Result<Self, TrajectoryError> {
        let index = Self::scan_index(&mut reader)?;
        let atom_count = index.first().map(|e| e.natoms).unwrap_or(0);
        Ok(Self {
            reader,
            index,
            atom_count,
            title: "stream.gro".to_string(),
        })
    }

    pub fn frame_count(&self) -> usize {
        self.index.len()
    }

    pub fn atom_count(&self) -> usize {
        self.atom_count
    }

    /// 扫描多帧 GRO 文件，记录每帧起始偏移量与头信息
    fn scan_index(reader: &mut R) -> Result<Vec<GroFrameIndexEntry>, TrajectoryError> {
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

            let mut buf_reader = BufReader::new(&mut *reader);
            let mut title_line = String::new();
            match buf_reader.read_line(&mut title_line) {
                Ok(0) => break, // 正常 EOF
                Ok(_) => {}
                Err(e) => return Err(TrajectoryError::Io(e.to_string())),
            }

            let mut natoms_line = String::new();
            if buf_reader
                .read_line(&mut natoms_line)
                .map_err(|e| TrajectoryError::Io(e.to_string()))?
                == 0
            {
                return Err(TrajectoryError::UnexpectedEof);
            }

            let natoms: usize = natoms_line.trim().parse().map_err(|_| {
                TrajectoryError::MalformedData(format!(
                    "invalid atom count: '{}'",
                    natoms_line.trim()
                ))
            })?;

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

            // 从标题行解析 t 和 step (如 "t= 10.00000 step= 500")
            let (time_ps, step) = parse_gro_title_time(&title_line);

            // 跳过 natoms 行原子行 + 1 行盒行
            for _ in 0..natoms {
                let mut line = String::new();
                if buf_reader
                    .read_line(&mut line)
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?
                    == 0
                {
                    return Err(TrajectoryError::TruncatedFile {
                        expected_bytes: 0,
                        actual_bytes: 0,
                    });
                }
            }
            let mut box_line = String::new();
            if buf_reader
                .read_line(&mut box_line)
                .map_err(|e| TrajectoryError::Io(e.to_string()))?
                == 0
            {
                return Err(TrajectoryError::UnexpectedEof);
            }

            entries.push(GroFrameIndexEntry {
                byte_offset: offset,
                step: step.unwrap_or(frame_idx as i32),
                time_ps: time_ps.unwrap_or(frame_idx as f64),
                natoms,
            });

            // 获取读取后的流位置并同步回底流
            let current_pos = buf_reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            reader
                .seek(SeekFrom::Start(current_pos))
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            frame_idx += 1;
        }

        if entries.is_empty() {
            return Err(TrajectoryError::UnexpectedEof);
        }

        Ok(entries)
    }

    /// 读取单个 GRO 帧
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

        let mut buf_reader = BufReader::new(&mut self.reader);
        let mut title_line = String::new();
        buf_reader
            .read_line(&mut title_line)
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        let mut natoms_line = String::new();
        buf_reader
            .read_line(&mut natoms_line)
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let natoms: usize = natoms_line
            .trim()
            .parse()
            .map_err(|_| TrajectoryError::MalformedData("invalid atom count in frame".into()))?;

        let mut positions = Vec::with_capacity(natoms);
        for _ in 0..natoms {
            let mut line = String::new();
            if buf_reader
                .read_line(&mut line)
                .map_err(|e| TrajectoryError::Io(e.to_string()))?
                == 0
            {
                return Err(TrajectoryError::UnexpectedEof);
            }
            let bytes = line.as_bytes();
            if bytes.len() < 20 {
                return Err(TrajectoryError::MalformedData(
                    "GRO atom line too short".into(),
                ));
            }
            // 坐标部分从第 20 字节开始
            let rest = &line[20..];
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() < 3 {
                return Err(TrajectoryError::MalformedData(
                    "missing xyz coordinates in GRO atom line".into(),
                ));
            }
            let x: f32 = parts[0]
                .parse()
                .map_err(|_| TrajectoryError::MalformedData("invalid float X".into()))?;
            let y: f32 = parts[1]
                .parse()
                .map_err(|_| TrajectoryError::MalformedData("invalid float Y".into()))?;
            let z: f32 = parts[2]
                .parse()
                .map_err(|_| TrajectoryError::MalformedData("invalid float Z".into()))?;
            // nm 转 Å
            positions.push([x * 10.0, y * 10.0, z * 10.0]);
        }

        let mut box_line = String::new();
        if buf_reader
            .read_line(&mut box_line)
            .map_err(|e| TrajectoryError::Io(e.to_string()))?
            == 0
        {
            return Err(TrajectoryError::UnexpectedEof);
        }
        let box_vals: Vec<f64> = box_line
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        let cell = UnitCell::from_gro_box_nm(&box_vals);

        Ok(TrajectoryFrame::new(
            entry.step,
            entry.time_ps,
            positions,
            cell,
        ))
    }
}

impl<R: Read + Seek + Send> Trajectory for GroTrajectory<R> {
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

/// 解析 GRO 标题行中的 t=... 与 step=...
fn parse_gro_title_time(title: &str) -> (Option<f64>, Option<i32>) {
    let mut time = None;
    let mut step = None;

    let parts = title.split(['=', ' ', ',']);
    let mut last_key = "";
    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if last_key == "t" {
            if let Ok(val) = trimmed.parse::<f64>() {
                time = Some(val);
            }
            last_key = "";
        } else if last_key == "step" {
            if let Ok(val) = trimmed.parse::<i32>() {
                step = Some(val);
            }
            last_key = "";
        } else if trimmed == "t" || trimmed == "step" {
            last_key = trimmed;
        }
    }

    (time, step)
}
