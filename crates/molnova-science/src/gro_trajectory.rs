//! Multi-frame GRO Trajectory — 多帧拼接 GRO 轨迹流式解析器 (F6-01 / P5-03)
//!
//! 满足 F6-01 与 P5-03 规范契约：
//! - `GroFrameReader` / `GroTrajectory` 复用 `molnova_io::gro::{parse_gro_atom, parse_box, parse_gro_title_metadata}` 解析每一帧
//! - 仅在标题含可解析 `t=` 字段时抽取时间，绝不猜测或虚构时间（`explicit_time_ps(index) -> Option<f64>`）
//! - 支持可选持久化 `FrameOffsetIndex` 快速 seek（`open_with_offset_index` / `to_offset_index`）
//! - 严格校验各帧固定 topology 原子数一致性、零帧、尾部截断与每帧不同晶胞（正交/三斜）

use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use molnova_core::trajectory::FrameOffsetIndex;
use molnova_io::gro::{parse_box, parse_gro_atom, parse_gro_title_metadata};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// GRO 轨迹帧索引项
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroFrameIndexEntry {
    pub byte_offset: u64,
    pub byte_len: u64,
    pub step: Option<i32>,
    /// 仅当 GRO 标题显式提供可解析 `t=` 字段时为 `Some`，绝不猜测
    pub explicit_time_ps: Option<f64>,
    pub natoms: usize,
}

/// 多帧 GRO 轨迹读取器（F6-01 `GroTrajectory` / P5-03 `GroFrameReader`）
pub struct GroTrajectory<R> {
    reader: R,
    index: Vec<GroFrameIndexEntry>,
    atom_count: usize,
    title: String,
    source_size_bytes: u64,
}

/// P5-03 契约公开类型别名
pub type GroFrameReader<R> = GroTrajectory<R>;

impl GroTrajectory<BufReader<File>> {
    /// 打开文件并流式扫描建立帧索引
    pub fn open(path: &Path) -> Result<Self, TrajectoryError> {
        let file = File::open(path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let source_size_bytes = file
            .metadata()
            .map_err(|e| TrajectoryError::Io(e.to_string()))?
            .len();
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
            source_size_bytes,
        })
    }

    /// 通过可选持久化 `FrameOffsetIndex` 打开多帧 GRO：
    /// 若索引存在且文件大小匹配则直接复用（免全文件扫描）；否则流式扫描并落盘保存索引
    pub fn open_with_offset_index(
        gro_path: &Path,
        index_path: &Path,
    ) -> Result<Self, TrajectoryError> {
        let file = File::open(gro_path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let source_size_bytes = file
            .metadata()
            .map_err(|e| TrajectoryError::Io(e.to_string()))?
            .len();

        if index_path.is_file()
            && let Ok(disk_idx) = FrameOffsetIndex::load_from_disk(index_path)
            && disk_idx.source_size_bytes == source_size_bytes
            && !disk_idx.is_empty()
        {
            let entries: Vec<GroFrameIndexEntry> = disk_idx
                .entries
                .iter()
                .map(|e| GroFrameIndexEntry {
                    byte_offset: e.byte_offset,
                    byte_len: e.byte_len,
                    step: None,
                    explicit_time_ps: if e.time_ps.is_finite() {
                        Some(e.time_ps)
                    } else {
                        None
                    },
                    natoms: disk_idx.topology_atom_count,
                })
                .collect();
            let title = gro_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("trajectory.gro")
                .to_string();
            return Ok(Self {
                reader: BufReader::new(file),
                index: entries,
                atom_count: disk_idx.topology_atom_count,
                title,
                source_size_bytes,
            });
        }

        let opened = Self::open(gro_path)?;
        let offset_idx = opened.to_offset_index();
        let _ = offset_idx.save_to_disk(index_path);
        Ok(opened)
    }
}

impl<R: Read + Seek> GroTrajectory<R> {
    /// 从任意 `Read + Seek` 流中构建
    pub fn new(mut reader: R) -> Result<Self, TrajectoryError> {
        let source_size_bytes = reader
            .seek(SeekFrom::End(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let index = Self::scan_index(&mut reader)?;
        let atom_count = index.first().map(|e| e.natoms).unwrap_or(0);
        Ok(Self {
            reader,
            index,
            atom_count,
            title: "stream.gro".to_string(),
            source_size_bytes,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.index.len()
    }

    pub fn atom_count(&self) -> usize {
        self.atom_count
    }

    /// 返回指定帧在标题中显式给出的时间（ps）；若标题未提供时间则返回 `None`（绝不猜测）
    pub fn explicit_time_ps(&self, index: usize) -> Option<f64> {
        self.index.get(index).and_then(|e| e.explicit_time_ps)
    }

    /// 导出可落盘的 `FrameOffsetIndex`（未提供显式时间的帧记为 `f64::NAN` 哨兵）
    pub fn to_offset_index(&self) -> FrameOffsetIndex {
        let mut idx = FrameOffsetIndex::new(self.atom_count, self.source_size_bytes);
        for e in &self.index {
            idx.push(
                e.byte_offset,
                e.byte_len,
                e.explicit_time_ps.unwrap_or(f64::NAN),
            );
        }
        idx
    }

    /// 扫描多帧 GRO 文件，记录每帧起始字节偏移量与头信息
    fn scan_index(reader: &mut R) -> Result<Vec<GroFrameIndexEntry>, TrajectoryError> {
        let mut entries = Vec::new();
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        let mut expected_natoms: Option<usize> = None;
        let mut frame_idx = 0usize;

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

            // 忽略文件末尾纯空行
            if title_line.trim().is_empty() {
                let pos = buf_reader
                    .stream_position()
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?;
                let mut peek = String::new();
                if buf_reader
                    .read_line(&mut peek)
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?
                    == 0
                {
                    break;
                }
                // 若空行后还有内容，则把空行当作标题行恢复读取位置
                buf_reader
                    .seek(SeekFrom::Start(pos))
                    .map_err(|e| TrajectoryError::Io(e.to_string()))?;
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
                    "invalid atom count at frame {frame_idx}: '{}'",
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

            let (explicit_time_ps, step) = parse_gro_title_metadata(&title_line);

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
            // 校验盒行合法（3 或 9 分量，拒绝尾部不完整盒行）
            parse_box(
                box_line.trim_end_matches(['\r', '\n']),
                frame_idx + 1,
                "gro_traj",
            )
            .map_err(|e| TrajectoryError::MalformedData(e.to_string()))?;

            let current_pos = buf_reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            entries.push(GroFrameIndexEntry {
                byte_offset: offset,
                byte_len: current_pos.saturating_sub(offset),
                step,
                explicit_time_ps,
                natoms,
            });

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

    /// 复用 `molnova_io::gro::{parse_gro_atom, parse_box}` 解析单个 GRO 帧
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
        let (title_time, title_step) = parse_gro_title_metadata(&title_line);

        let mut natoms_line = String::new();
        buf_reader
            .read_line(&mut natoms_line)
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let natoms: usize = natoms_line
            .trim()
            .parse()
            .map_err(|_| TrajectoryError::MalformedData("invalid atom count in frame".into()))?;
        if natoms != self.atom_count {
            return Err(TrajectoryError::AtomCountMismatch {
                expected: self.atom_count,
                got: natoms,
                frame: index,
            });
        }

        let mut positions = Vec::with_capacity(natoms);
        for atom_i in 0..natoms {
            let mut line = String::new();
            if buf_reader
                .read_line(&mut line)
                .map_err(|e| TrajectoryError::Io(e.to_string()))?
                == 0
            {
                return Err(TrajectoryError::UnexpectedEof);
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            let parsed = parse_gro_atom(trimmed, atom_i + 3, &self.title, false)
                .map_err(|e| TrajectoryError::MalformedData(e.to_string()))?;
            positions.push([
                parsed.position.0[0] as f32,
                parsed.position.0[1] as f32,
                parsed.position.0[2] as f32,
            ]);
        }

        let mut box_line = String::new();
        if buf_reader
            .read_line(&mut box_line)
            .map_err(|e| TrajectoryError::Io(e.to_string()))?
            == 0
        {
            return Err(TrajectoryError::UnexpectedEof);
        }
        let cell = parse_box(
            box_line.trim_end_matches(['\r', '\n']),
            natoms + 3,
            &self.title,
        )
        .map_err(|e| TrajectoryError::MalformedData(e.to_string()))?;

        let step = title_step.or(entry.step).unwrap_or(index as i32);
        let time_ps = title_time.or(entry.explicit_time_ps).unwrap_or(0.0);

        Ok(TrajectoryFrame::new(step, time_ps, positions, Some(cell)))
    }

    /// 顺序迭代全部连接帧（P5-03 契约方法）
    pub fn read_all_frames(&mut self) -> Result<Vec<TrajectoryFrame>, TrajectoryError> {
        let total = self.frame_count();
        let mut frames = Vec::with_capacity(total);
        for i in 0..total {
            frames.push(self.read_frame(i)?);
        }
        Ok(frames)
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

#[cfg(test)]
mod p5_03_tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use std::io::Cursor;

    #[test]
    fn verify_p5_03_three_concatenated_gro_frames_time_extraction_triclinic_and_offset_index() {
        // 3 个连接 GRO 帧：
        // - 第 0 帧：显式 t= 0.0 step= 0，正交盒，含无空格负坐标（验证复用 molnova-io 固定列宽解析）
        // - 第 1 帧：显式 t= 12.50 step= 250，三斜 9 分量盒
        // - 第 2 帧：标题无时间字段 -> explicit_time_ps(2) 必须返回 None（绝不猜测！）
        let gro_3frames = concat!(
            "Frame zero, t= 0.00000 step= 0\n",
            "    3\n",
            "    1ALA      N    1  -1.000  -2.000  -3.000\n",
            "    1ALA     CA    2-100.123-200.456-300.789\n",
            "    1ALA      C    3   0.500   0.600   0.700\n",
            "   4.00000   4.00000   4.00000\n",
            "Frame one, t= 12.50000 step= 250\n",
            "    3\n",
            "    1ALA      N    1  -0.900  -1.900  -2.900\n",
            "    1ALA     CA    2-100.000-200.000-300.000\n",
            "    1ALA      C    3   0.600   0.700   0.800\n",
            "   4.50000   4.20000   4.80000   0.00000   0.00000   0.50000   0.00000   0.20000   0.10000\n",
            "Frame two without any timestamp label\n",
            "    3\n",
            "    1ALA      N    1   0.100   0.200   0.300\n",
            "    1ALA     CA    2   0.400   0.500   0.600\n",
            "    1ALA      C    3   0.700   0.800   0.900\n",
            "   5.00000   5.00000   5.00000\n",
        );

        let dir = std::env::temp_dir().join("molnova_verify_p5_03");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gro_path = dir.join("concat_3frames.gro");
        let idx_path = dir.join("concat_3frames.tidx");
        std::fs::write(&gro_path, gro_3frames).unwrap();

        // 1. 首次打开自动扫描并落盘偏移索引，第二次打开直接复用偏移索引
        let mut reader = GroFrameReader::open_with_offset_index(&gro_path, &idx_path).unwrap();
        assert!(idx_path.is_file(), "offset index must be persisted on disk");
        assert_eq!(reader.frame_count(), 3);
        assert_eq!(reader.atom_count(), 3);

        assert_eq!(reader.explicit_time_ps(0), Some(0.0));
        assert_eq!(reader.explicit_time_ps(1), Some(12.5));
        assert_eq!(
            reader.explicit_time_ps(2),
            None,
            "missing timestamp in GRO title must remain None (never guessed)"
        );

        let frames = reader.read_all_frames().unwrap();
        assert_eq!(frames.len(), 3);
        // 验证无空格负坐标精确解析（nm -> Å）
        assert!((frames[0].positions[1][0] - (-1001.23)).abs() < 1e-2);
        assert!((frames[0].positions[1][1] - (-2004.56)).abs() < 1e-2);
        assert!((frames[0].positions[1][2] - (-3007.89)).abs() < 1e-2);
        // 验证不同晶胞正确更新
        assert!((frames[0].cell.unwrap().a - 40.0).abs() < 1e-3);
        assert!((frames[1].cell.unwrap().a - 45.0).abs() < 1e-3);
        assert!((frames[2].cell.unwrap().a - 50.0).abs() < 1e-3);

        // 从持久化索引重新打开并随机跳帧验证一致
        let mut reader_indexed =
            GroFrameReader::open_with_offset_index(&gro_path, &idx_path).unwrap();
        assert_eq!(reader_indexed.explicit_time_ps(2), None);
        let f2 = reader_indexed.read_frame(2).unwrap();
        let f0 = reader_indexed.read_frame(0).unwrap();
        assert_eq!(f2.xyz_hash, frames[2].xyz_hash);
        assert_eq!(f0.xyz_hash, frames[0].xyz_hash);

        // 真实 GPU 渲染第 2 帧截图（960x540）用于 P5-03 视觉证据
        if let Ok(ctx) = molnova_render::context::RenderContext::probe_headless() {
            let mut mol = Molecule::new();
            for (i, p) in f2.positions.iter().enumerate() {
                mol.atoms
                    .push(
                        PositionAngstrom([p[0] as f64, p[1] as f64, p[2] as f64]),
                        ElementIndex(if i == 0 { 7 } else { 6 }),
                        0,
                        0,
                        0,
                    )
                    .unwrap();
            }
            let scene = molnova_render::upload::GpuScene::upload(&ctx.device, &ctx.queue, &mol)
                .expect("upload GRO trajectory frame");
            let mut renderer = molnova_render::renderer::SceneRenderer::new(&ctx);
            renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
            let out_png = std::env::temp_dir().join("molnova_p5_03_scene.png");
            let _ = renderer
                .render_scene_offscreen(&ctx, &scene, (960, 540), Some(&out_png))
                .expect("render GRO trajectory frame offscreen");
            assert!(out_png.is_file());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_p5_03_atom_count_mismatch_zero_frames_and_truncated_tail_rejected() {
        // 1. 反例：第二帧原子数变化必须报 AtomCountMismatch (topology mismatch)
        let mismatch_gro = concat!(
            "Frame 0, t= 0.0\n",
            "    2\n",
            "    1ALA      N    1   0.100   0.200   0.300\n",
            "    1ALA     CA    2   0.400   0.500   0.600\n",
            "   3.0 3.0 3.0\n",
            "Frame 1, t= 1.0\n",
            "    3\n",
            "    1ALA      N    1   0.100   0.200   0.300\n",
            "    1ALA     CA    2   0.400   0.500   0.600\n",
            "    1ALA      C    3   0.700   0.800   0.900\n",
            "   3.0 3.0 3.0\n",
        );
        let err = GroFrameReader::new(Cursor::new(mismatch_gro.as_bytes()))
            .err()
            .expect("changing atom count in frame 1 must error");
        assert!(matches!(
            err,
            TrajectoryError::AtomCountMismatch {
                expected: 2,
                got: 3,
                frame: 1
            }
        ));

        // 2. 边界/反例：0 帧空文件必须拒绝
        assert!(GroFrameReader::new(Cursor::new(b"" as &[u8])).is_err());

        // 3. 反例：尾部不完整（缺少 box 行或原子行截断）必须拒绝
        let truncated_tail = concat!(
            "Frame 0, t= 0.0\n",
            "    2\n",
            "    1ALA      N    1   0.100   0.200   0.300\n",
            "    1ALA     CA    2   0.400   0.500   0.600\n",
            "   3.0 3.0 3.0\n",
            "Frame 1 truncated\n",
            "    2\n",
            "    1ALA      N    1   0.100   0.200   0.300\n",
        );
        assert!(GroFrameReader::new(Cursor::new(truncated_tail.as_bytes())).is_err());
    }
}
