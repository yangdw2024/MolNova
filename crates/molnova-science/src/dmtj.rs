//! DynaMol Binary Trajectory (`.dmtj` v1 & v2) Streaming Reader.
//!
//! Native zero-dependency parser for DynaMol `DMTJ` trajectories (`v1` full `f32` 12B/atom
//! and `v2` bounding-box `u16` quantized 6B/atom), supporting frame offset indexing, random-access
//! `seek`, and topology-versioned solvent evaporation streams (converting `nm` -> `Å`).

use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use molnova_core::molecule::UnitCell;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub const DMTJ_MAGIC: &[u8; 4] = b"DMTJ";
pub const DMTJ_FORMAT_V1: u32 = 1;
pub const DMTJ_FORMAT_V2_QUANT16: u32 = 2;

/// Metadata for a single indexed `.dmtj` frame on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DmtjFrameIndexEntry {
    pub file_offset: u64,
    pub topology_version: u64,
    pub step: u64,
    pub time_ps: f64,
    pub atom_count: usize,
}

/// Streaming random-access reader for DynaMol `.dmtj` v1/v2 trajectories.
pub struct DmtjReader<R> {
    reader: R,
    version: u32,
    initial_atom_count: usize,
    has_variable_atom_count: bool,
    frames: Vec<DmtjFrameIndexEntry>,
}

impl DmtjReader<BufReader<File>> {
    pub fn open(path: &Path) -> Result<Self, TrajectoryError> {
        let f = File::open(path).map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let file_len = f
            .metadata()
            .map_err(|e| TrajectoryError::Io(e.to_string()))?
            .len();
        Self::from_reader_with_len(BufReader::new(f), Some(file_len))
    }
}

impl<R: Read + Seek> DmtjReader<R> {
    pub fn new(reader: R) -> Result<Self, TrajectoryError> {
        Self::from_reader_with_len(reader, None)
    }

    fn from_reader_with_len(mut reader: R, file_len: Option<u64>) -> Result<Self, TrajectoryError> {
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;
        let mut hdr = [0u8; 8];
        reader.read_exact(&mut hdr).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                TrajectoryError::UnexpectedEof
            } else {
                TrajectoryError::Io(e.to_string())
            }
        })?;
        if &hdr[0..4] != DMTJ_MAGIC {
            let got = i32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
            return Err(TrajectoryError::InvalidMagic(got));
        }
        let version = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if version != DMTJ_FORMAT_V1 && version != DMTJ_FORMAT_V2_QUANT16 {
            return Err(TrajectoryError::MalformedData(format!(
                "unsupported DMTJ format version {version} (supported: 1, 2)"
            )));
        }

        let mut frames = Vec::new();
        let mut initial_atom_count: Option<usize> = None;
        let mut has_variable_atom_count = false;
        let mut u64_buf = [0u8; 8];
        let mut u32_buf = [0u8; 4];

        loop {
            let frame_offset = reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            match reader.read_exact(&mut u64_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(TrajectoryError::Io(e.to_string())),
            }
            let topology_version = u64::from_le_bytes(u64_buf);
            reader
                .read_exact(&mut u64_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            let step = u64::from_le_bytes(u64_buf);
            reader
                .read_exact(&mut u64_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            let time_ps = f64::from_le_bytes(u64_buf);
            if !time_ps.is_finite() {
                return Err(TrajectoryError::MalformedData(
                    "non-finite time_ps in DMTJ frame header".to_string(),
                ));
            }

            // Skip 6 f64 cell entries (48 bytes) during index scan, but validate bounds
            let after_cell = reader
                .seek(SeekFrom::Current(48))
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            if let Some(flen) = file_len
                && after_cell > flen
            {
                return Err(TrajectoryError::UnexpectedEof);
            }

            reader
                .read_exact(&mut u32_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            let n = u32::from_le_bytes(u32_buf) as usize;
            if n > 100_000_000 {
                return Err(TrajectoryError::MalformedData(format!(
                    "DMTJ frame atom count {n} exceeds safety bound"
                )));
            }

            let body_bytes: u64 = if version == DMTJ_FORMAT_V2_QUANT16 {
                24u64.saturating_add((n as u64).saturating_mul(6))
            } else {
                (n as u64).saturating_mul(12)
            };
            let cur = reader
                .stream_position()
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;
            let end_pos = cur.checked_add(body_bytes).ok_or_else(|| {
                TrajectoryError::MalformedData("DMTJ frame byte offset overflow".to_string())
            })?;
            if let Some(flen) = file_len
                && end_pos > flen
            {
                return Err(TrajectoryError::TruncatedFile {
                    expected_bytes: end_pos as usize,
                    actual_bytes: flen as usize,
                });
            }
            reader
                .seek(SeekFrom::Start(end_pos))
                .map_err(|e| TrajectoryError::Io(e.to_string()))?;

            if let Some(first_n) = initial_atom_count {
                if n != first_n {
                    has_variable_atom_count = true;
                }
            } else {
                initial_atom_count = Some(n);
            }

            frames.push(DmtjFrameIndexEntry {
                file_offset: frame_offset,
                topology_version,
                step,
                time_ps,
                atom_count: n,
            });
        }

        if frames.is_empty() {
            return Err(TrajectoryError::MalformedData(
                "DMTJ trajectory contains 0 frames".to_string(),
            ));
        }

        Ok(Self {
            reader,
            version,
            initial_atom_count: initial_atom_count.unwrap_or(0),
            has_variable_atom_count,
            frames,
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn atom_count(&self) -> usize {
        self.initial_atom_count
    }

    pub fn has_variable_atom_count(&self) -> bool {
        self.has_variable_atom_count
    }

    pub fn index_entries(&self) -> &[DmtjFrameIndexEntry] {
        &self.frames
    }

    pub fn read_frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        let total = self.frames.len();
        let entry = self
            .frames
            .get(index)
            .copied()
            .ok_or(TrajectoryError::FrameOutOfBounds { index, total })?;

        self.reader
            .seek(SeekFrom::Start(entry.file_offset))
            .map_err(|e| TrajectoryError::Io(e.to_string()))?;

        let mut hdr = [0u8; 76]; // 8 (topo) + 8 (step) + 8 (time) + 48 (cell) + 4 (n)
        self.reader
            .read_exact(&mut hdr)
            .map_err(|_| TrajectoryError::UnexpectedEof)?;

        let step_u64 = u64::from_le_bytes([
            hdr[8], hdr[9], hdr[10], hdr[11], hdr[12], hdr[13], hdr[14], hdr[15],
        ]);
        let time_ps = f64::from_le_bytes([
            hdr[16], hdr[17], hdr[18], hdr[19], hdr[20], hdr[21], hdr[22], hdr[23],
        ]);
        if !time_ps.is_finite() {
            return Err(TrajectoryError::MalformedData(
                "non-finite time_ps in DMTJ frame".to_string(),
            ));
        }

        let mut c = [0.0f64; 6];
        for (i, slot) in c.iter_mut().enumerate() {
            let off = 24 + i * 8;
            *slot = f64::from_le_bytes([
                hdr[off],
                hdr[off + 1],
                hdr[off + 2],
                hdr[off + 3],
                hdr[off + 4],
                hdr[off + 5],
                hdr[off + 6],
                hdr[off + 7],
            ]);
            if !slot.is_finite() {
                return Err(TrajectoryError::MalformedData(
                    "non-finite unit cell value in DMTJ frame".to_string(),
                ));
            }
        }
        let n = u32::from_le_bytes([hdr[72], hdr[73], hdr[74], hdr[75]]) as usize;

        // DynaMol Cell stores diagonal=[lx, ly, lz] and tilt=[xy, xz, yz] in nm.
        // GRO 9-component nm vector order: v1(x), v2(y), v3(z), v1(y)=0, v1(z)=0, v2(x)=xy, v2(z)=0, v3(x)=xz, v3(y)=yz
        let cell = if c[3].abs() < 1e-12 && c[4].abs() < 1e-12 && c[5].abs() < 1e-12 {
            UnitCell::from_gro_box_nm(&[c[0], c[1], c[2]])
        } else {
            UnitCell::from_gro_box_nm(&[c[0], c[1], c[2], 0.0, 0.0, c[3], 0.0, c[4], c[5]])
        };

        let mut positions = Vec::with_capacity(n);
        if self.version == DMTJ_FORMAT_V2_QUANT16 {
            let mut bbox_buf = [0u8; 24];
            self.reader
                .read_exact(&mut bbox_buf)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            let mut min_nm = [0.0f64; 3];
            let mut span_nm = [0.0f64; 3];
            for a in 0..3 {
                let off = a * 8;
                let mn = f32::from_le_bytes([
                    bbox_buf[off],
                    bbox_buf[off + 1],
                    bbox_buf[off + 2],
                    bbox_buf[off + 3],
                ]) as f64;
                let sp = f32::from_le_bytes([
                    bbox_buf[off + 4],
                    bbox_buf[off + 5],
                    bbox_buf[off + 6],
                    bbox_buf[off + 7],
                ]) as f64;
                if !mn.is_finite() || !sp.is_finite() || sp < 0.0 {
                    return Err(TrajectoryError::MalformedData(
                        "invalid bounding-box quantization header in DMTJ v2 frame".to_string(),
                    ));
                }
                min_nm[a] = mn;
                span_nm[a] = sp;
            }
            let mut raw = vec![0u8; n * 6];
            self.reader
                .read_exact(&mut raw)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            for chunk in raw.as_chunks::<6>().0 {
                let qx = u16::from_le_bytes([chunk[0], chunk[1]]) as f64;
                let qy = u16::from_le_bytes([chunk[2], chunk[3]]) as f64;
                let qz = u16::from_le_bytes([chunk[4], chunk[5]]) as f64;
                let x_ang = ((min_nm[0] + (qx / 65535.0) * span_nm[0]) * 10.0) as f32;
                let y_ang = ((min_nm[1] + (qy / 65535.0) * span_nm[1]) * 10.0) as f32;
                let z_ang = ((min_nm[2] + (qz / 65535.0) * span_nm[2]) * 10.0) as f32;
                positions.push([x_ang, y_ang, z_ang]);
            }
        } else {
            let mut raw = vec![0u8; n * 12];
            self.reader
                .read_exact(&mut raw)
                .map_err(|_| TrajectoryError::UnexpectedEof)?;
            for chunk in raw.as_chunks::<12>().0 {
                let x_nm = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let y_nm = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                let z_nm = f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
                if !x_nm.is_finite() || !y_nm.is_finite() || !z_nm.is_finite() {
                    return Err(TrajectoryError::MalformedData(
                        "non-finite atom coordinates in DMTJ v1 frame".to_string(),
                    ));
                }
                positions.push([x_nm * 10.0, y_nm * 10.0, z_nm * 10.0]);
            }
        }

        let step_i32 = i32::try_from(step_u64).unwrap_or(i32::MAX);
        Ok(TrajectoryFrame::new(step_i32, time_ps, positions, cell))
    }
}

impl<R: Read + Seek + Send> Trajectory for DmtjReader<R> {
    fn frame_count(&self) -> usize {
        self.frames.len()
    }

    fn atom_count(&self) -> usize {
        self.initial_atom_count
    }

    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        self.read_frame(index)
    }

    fn title(&self) -> &str {
        "DynaMol DMTJ Trajectory"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode_dmtj_v2_sample() -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(DMTJ_MAGIC);
        buf.extend_from_slice(&DMTJ_FORMAT_V2_QUANT16.to_le_bytes());

        // Frame 0: 2 atoms in 2.0 x 2.0 x 3.0 nm box
        buf.extend_from_slice(&0u64.to_le_bytes()); // topology_version
        buf.extend_from_slice(&100u64.to_le_bytes()); // step
        buf.extend_from_slice(&0.2f64.to_le_bytes()); // time_ps
        for v in [2.0f64, 2.0, 3.0, 0.0, 0.0, 0.0] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&2u32.to_le_bytes()); // 2 atoms
        // min/span per axis (x: [0.5, span 1.0], y: [0.2, span 1.0], z: [0.1, span 2.0])
        for (mn, sp) in [(0.5f32, 1.0f32), (0.2, 1.0), (0.1, 2.0)] {
            buf.extend_from_slice(&mn.to_le_bytes());
            buf.extend_from_slice(&sp.to_le_bytes());
        }
        // Atom 0 at min (q=0,0,0) -> (5.0, 2.0, 1.0) Å
        for q in [0u16, 0, 0] {
            buf.extend_from_slice(&q.to_le_bytes());
        }
        // Atom 1 at max (q=65535,65535,65535) -> (15.0, 12.0, 21.0) Å
        for q in [65535u16, 65535, 65535] {
            buf.extend_from_slice(&q.to_le_bytes());
        }
        buf
    }

    #[test]
    fn dmtj_v2_reader_converts_nm_to_angstrom_and_parses_cell() {
        let bytes = encode_dmtj_v2_sample();
        let mut reader = DmtjReader::new(Cursor::new(bytes)).expect("open dmtj v2");
        assert_eq!(reader.version(), 2);
        assert_eq!(reader.frame_count(), 1);
        assert_eq!(reader.atom_count(), 2);

        let f = reader.read_frame(0).expect("frame 0");
        assert_eq!(f.step, 100);
        assert!((f.time_ps - 0.2).abs() < 1e-9);
        assert!((f.positions[0][0] - 5.0).abs() < 1e-3);
        assert!((f.positions[1][2] - 21.0).abs() < 1e-3);
        let cell = f.cell.expect("unit cell");
        assert!((cell.a - 20.0).abs() < 1e-6);
        assert!((cell.c - 30.0).abs() < 1e-6);
    }
}
