//! Format Registry and Detection Engine (F7-01 / P6-01)
//!
//! 支持格式注册表、扩展名+魔数+内容多级探测、能力矩阵查询与统一 `AtomBatchSink` 流式导入适配：
//! - 扩展名不可信（例如重命名为 `.txt`）时读取文件魔数与文本特征可靠探测已知格式
//! - 未知格式返回 `SupportedFormat::Unknown` 与清晰支持格式清单，绝不崩溃或假识别
//! - 统一导入进度、协作取消 (`AtomicBool`) 与 `molnova_io::streaming::AtomBatchSink` 适配接口

use crate::cif::{looks_like_cif, parse_cif};
use crate::error::CompatError;
use crate::mol_sdf::parse_mol_sdf;
use crate::mol2::parse_mol2;
use crate::pqr::parse_pqr;
use crate::vasp::parse_vasp;
use crate::xyz::parse_xyz;
use molnova_core::atom::PositionAngstrom;
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use molnova_io::gro::parse_gro;
use molnova_io::pdb::parse_pdb;
use molnova_io::streaming::{
    AtomBatch, AtomBatchSink, ParseOptions, ParseSummary, ParsedAtomRecord, SourceMeta,
};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use thiserror::Error;

/// 支持的分子化学与计算材料文件格式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SupportedFormat {
    Pdb,
    Gro,
    Cif,
    Xyz,
    Mol,
    Sdf,
    Mol2,
    Pqr,
    Psf,
    VaspPoscar,
    Trr,
    Dcd,
    Lammpstrj,
    Xdatcar,
    Cube,
    Dx,
    Mrc,
    Phi,
    Xsf,
    Unknown,
}

/// P6-01 契约类型别名：`FormatId`
pub type FormatId = SupportedFormat;

impl SupportedFormat {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Pdb => "PDB (Protein Data Bank)",
            Self::Gro => "GRO (GROMACS Coordinate)",
            Self::Cif => "CIF/mmCIF (Crystallographic & PDBx/mmCIF)",
            Self::Xyz => "XYZ (Cartesian Coordinate)",
            Self::Mol => "MOL (MDL Molfile V2000/V3000)",
            Self::Sdf => "SDF (Structure-Data File)",
            Self::Mol2 => "MOL2 (Tripos Sybyl Mol2)",
            Self::Pqr => "PQR (Charge and Radius PDB)",
            Self::Psf => "PSF (CHARMM/X-PLOR Protein Structure File)",
            Self::VaspPoscar => "VASP/POSCAR (VASP Lattice and Positions)",
            Self::Trr => "TRR (GROMACS Binary Trajectory)",
            Self::Dcd => "DCD (CHARMM/NAMD Binary Trajectory)",
            Self::Lammpstrj => "LAMMPS Trajectory (Dump)",
            Self::Xdatcar => "XDATCAR (VASP Trajectory)",
            Self::Cube => "CUBE (Gaussian Volumetric Cube)",
            Self::Dx => "OpenDX (Electrostatic Scalar Field)",
            Self::Mrc => "MRC/CCP4 (Cryo-EM Density Map)",
            Self::Phi => "PHI (DelPhi/GRASP Electrostatic Potential)",
            Self::Xsf => "XSF/AXSF (XCrySDen Structure & 3D Datagrid)",
            Self::Unknown => "Unknown Format",
        }
    }
}

/// 格式实现支持级别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormatSupportStatus {
    Supported,
    Partial,
    Unsupported,
}

/// 格式能力矩阵
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCapability {
    pub can_read_atoms: bool,
    pub can_read_bonds: bool,
    pub can_read_cell: bool,
    pub can_read_charges: bool,
    pub can_read_multiple_frames: bool,
}

/// 格式注册表静态描述符
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatDescriptor {
    pub id: FormatId,
    pub display_name: &'static str,
    pub extensions: &'static [&'static str],
    pub capabilities: FormatCapability,
    pub support_status: FormatSupportStatus,
}

/// 统一导入错误类型（覆盖未知格式、魔数冲突、取消与底层解析错误）
#[derive(Debug, Error)]
pub enum ImportError {
    #[error("I/O error reading '{path}': {message}")]
    Io { path: String, message: String },
    #[error(
        "Unsupported or unrecognized file format for '{path}'. Supported formats: {supported_list}"
    )]
    UnsupportedFormat {
        path: String,
        supported_list: String,
    },
    #[error("Import cancelled by user for '{path}'")]
    Cancelled { path: String },
    #[error("Format {format:?} parser error: {message}")]
    Parse { format: FormatId, message: String },
}

pub struct FormatRegistry;

impl FormatRegistry {
    /// 列出全部已注册格式及其准确能力标记
    pub fn registered_formats() -> Vec<FormatDescriptor> {
        let all = [
            (SupportedFormat::Pdb, &["pdb", "ent"][..]),
            (SupportedFormat::Gro, &["gro"][..]),
            (SupportedFormat::Cif, &["cif", "mmcif", "mcif"][..]),
            (SupportedFormat::Xyz, &["xyz"][..]),
            (SupportedFormat::Mol, &["mol"][..]),
            (SupportedFormat::Sdf, &["sdf"][..]),
            (SupportedFormat::Mol2, &["mol2"][..]),
            (SupportedFormat::Pqr, &["pqr"][..]),
            (SupportedFormat::Psf, &["psf"][..]),
            (
                SupportedFormat::VaspPoscar,
                &["vasp", "poscar", "contcar"][..],
            ),
            (SupportedFormat::Trr, &["trr"][..]),
            (SupportedFormat::Dcd, &["dcd"][..]),
            (SupportedFormat::Lammpstrj, &["lammpstrj", "dump"][..]),
            (SupportedFormat::Xdatcar, &["xdatcar"][..]),
            (SupportedFormat::Cube, &["cube"][..]),
            (SupportedFormat::Dx, &["dx"][..]),
            (SupportedFormat::Mrc, &["mrc", "ccp4", "map"][..]),
            (SupportedFormat::Phi, &["phi"][..]),
            (SupportedFormat::Xsf, &["xsf", "axsf"][..]),
        ];
        all.into_iter()
            .map(|(id, extensions)| FormatDescriptor {
                id,
                display_name: id.name(),
                extensions,
                capabilities: Self::capabilities(id),
                support_status: FormatSupportStatus::Supported,
            })
            .collect()
    }

    /// 格式化面向用户的全部支持格式清单（用于未知格式错误提示，绝不崩溃）
    pub fn supported_formats_summary() -> String {
        Self::registered_formats()
            .iter()
            .map(|d| format!("{} (.{})", d.display_name, d.extensions.join("/.")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// P6-01 契约：综合扩展名、二进制魔数与文本前缀可靠探测格式 (`FormatId`)
    ///
    /// 优先级：二进制魔数 -> 文本内容特征签名 -> 文件扩展名回退（防 `.txt` 等误导扩展名）
    pub fn detect_with_magic(
        extension: Option<&str>,
        magic: &[u8],
        content: Option<&str>,
    ) -> FormatId {
        // 1. 二进制魔数优先探测（即使文件被重命名为 .txt 也能准确识别）
        if magic.len() >= 4 {
            let be_u32 = u32::from_be_bytes([magic[0], magic[1], magic[2], magic[3]]);
            let le_u32 = u32::from_le_bytes([magic[0], magic[1], magic[2], magic[3]]);
            // GROMACS TRR magic = 1993
            if be_u32 == 1993 || le_u32 == 1993 {
                return SupportedFormat::Trr;
            }
            // CHARMM/NAMD DCD: 4-byte Fortran marker (84) followed by "CORD"
            if magic.len() >= 8 && (be_u32 == 84 || le_u32 == 84) && &magic[4..8] == b"CORD" {
                return SupportedFormat::Dcd;
            }
        }
        // CCP4/MRC/MAP: bytes 208..212 == "MAP "
        if magic.len() >= 212 && &magic[208..212] == b"MAP " {
            return SupportedFormat::Mrc;
        }

        // 2. 若未显式传入文本，尝试将 magic 前缀按 UTF-8 解码进行内容嗅探
        let owned_text;
        let text_opt = match content {
            Some(c) => Some(c),
            None => match std::str::from_utf8(magic) {
                Ok(s) => {
                    owned_text = s.to_string();
                    Some(owned_text.as_str())
                }
                Err(_) => None,
            },
        };

        let synthetic_path = extension.map(|e| {
            let clean = e.trim_start_matches('.');
            std::path::PathBuf::from(format!("probe.{clean}"))
        });
        Self::detect(synthetic_path.as_deref(), text_opt)
    }

    /// 读取文件前 4096 字节魔数与文本前缀并可靠探测格式
    pub fn detect_file(path: &Path) -> Result<FormatId, ImportError> {
        let mut file = std::fs::File::open(path).map_err(|e| ImportError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        let mut magic = vec![0u8; 4096];
        let n = file.read(&mut magic).map_err(|e| ImportError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        magic.truncate(n);

        let ext = path.extension().and_then(|s| s.to_str());
        let text = std::str::from_utf8(&magic).ok();
        Ok(Self::detect_with_magic(ext, &magic, text))
    }

    /// 自动检测分子文件格式（F7-01 兼容契约公开函数）
    pub fn detect(filename: Option<&Path>, content: Option<&str>) -> SupportedFormat {
        if let Some(txt) = content {
            let trimmed = txt.trim_start().trim_start_matches('\u{feff}');
            if trimmed.is_empty() {
                return SupportedFormat::Unknown;
            }

            // 1. MOL2 特征: 包含 @<TRIPOS>
            if trimmed.contains("@<TRIPOS>MOLECULE") || trimmed.contains("@<TRIPOS>ATOM") {
                return SupportedFormat::Mol2;
            }

            // 2. OpenDX 特征: 包含 class gridpositions
            if trimmed.contains("class gridpositions") || trimmed.contains("gridpositions counts") {
                return SupportedFormat::Dx;
            }

            // 3. LAMMPS dump 特征
            if trimmed.starts_with("ITEM: TIMESTEP") {
                return SupportedFormat::Lammpstrj;
            }

            // 4. VASP XDATCAR 特征
            if trimmed.contains("Direct configuration=")
                || trimmed.contains("Cartesian configuration=")
            {
                return SupportedFormat::Xdatcar;
            }

            // 5. SDF / MOL 特征
            if trimmed.contains("$$$$") {
                return SupportedFormat::Sdf;
            }
            if trimmed.contains("M  END") || trimmed.contains("V2000") || trimmed.contains("V3000")
            {
                if let Some(path) = filename
                    && let Some(ext) = path.extension().and_then(|e| e.to_str())
                    && ext.eq_ignore_ascii_case("sdf")
                {
                    return SupportedFormat::Sdf;
                }
                return SupportedFormat::Mol;
            }

            // 5b. CIF / PDBx-mmCIF 特征
            if looks_like_cif(trimmed) {
                return SupportedFormat::Cif;
            }

            // 6. PSF 特征
            if trimmed.starts_with("PSF") || trimmed.contains("!NATOM") {
                return SupportedFormat::Psf;
            }

            // 7. PDB / PQR 特征
            if trimmed.starts_with("HEADER")
                || trimmed.starts_with("ATOM  ")
                || trimmed.starts_with("HETATM")
                || trimmed.starts_with("CRYST1")
                || trimmed.starts_with("TITLE ")
                || trimmed.starts_with("MODEL ")
            {
                if let Some(path) = filename
                    && let Some(ext) = path.extension().and_then(|e| e.to_str())
                    && ext.eq_ignore_ascii_case("pqr")
                {
                    return SupportedFormat::Pqr;
                }
                return SupportedFormat::Pdb;
            }

            let lines: Vec<&str> = trimmed.lines().take(12).collect();

            // 8. VASP POSCAR 特征: 包含 Direct / Cartesian / Selective 关键字
            if lines.len() >= 7 {
                let has_vasp_mode = lines.iter().any(|l| {
                    let s = l.trim().to_ascii_lowercase();
                    s.starts_with("direct")
                        || s.starts_with("cartesian")
                        || s.starts_with("selective")
                });
                if has_vasp_mode {
                    return SupportedFormat::VaspPoscar;
                }
            }

            // 9. Gaussian CUBE 特征：第 3..6 行为 (int, f, f, f) 原子数+原点 与 3 个体素向量
            if lines.len() >= 6 {
                let is_int_3f = |line: &str| {
                    let p: Vec<&str> = line.split_whitespace().collect();
                    p.len() >= 4
                        && p[0].parse::<i64>().is_ok()
                        && p[1].parse::<f64>().is_ok()
                        && p[2].parse::<f64>().is_ok()
                        && p[3].parse::<f64>().is_ok()
                };
                if is_int_3f(lines[2])
                    && is_int_3f(lines[3])
                    && is_int_3f(lines[4])
                    && is_int_3f(lines[5])
                {
                    return SupportedFormat::Cube;
                }
            }

            // 10. XYZ 特征: 第一行为正整数 (原子数)，第三行为元素符号+三个浮点数
            if let Some(first_line) = lines.first()
                && let Ok(n_atoms) = first_line.trim().parse::<usize>()
                && n_atoms > 0
                && lines.len() >= 3
            {
                let third_line = lines[2].trim();
                let parts: Vec<&str> = third_line.split_whitespace().collect();
                if parts.len() >= 4
                    && parts[1].parse::<f64>().is_ok()
                    && parts[2].parse::<f64>().is_ok()
                    && parts[3].parse::<f64>().is_ok()
                {
                    return SupportedFormat::Xyz;
                }
            }

            // 11. GRO 特征: 第二行为正整数原子数，第三行符合固定列宽坐标行
            if lines.len() >= 3
                && let Ok(n_gro) = lines[1].trim().parse::<usize>()
                && n_gro > 0
                && lines[2].len() >= 40
            {
                let b = lines[2].as_bytes();
                let has_coords = std::str::from_utf8(&b[20..]).map(|tail| {
                    let toks: Vec<&str> = tail.split_whitespace().collect();
                    toks.len() >= 3 && toks[0..3].iter().all(|t| t.parse::<f64>().is_ok())
                });
                if matches!(has_coords, Ok(true)) {
                    return SupportedFormat::Gro;
                }
            }
        }

        // 回退机制：根据文件扩展名推断（忽略不可信扩展名如 .txt/.dat/.tmp）
        if let Some(path) = filename
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            match ext.to_ascii_lowercase().as_str() {
                "pdb" | "ent" => SupportedFormat::Pdb,
                "gro" => SupportedFormat::Gro,
                "cif" | "mmcif" | "mcif" => SupportedFormat::Cif,
                "xyz" => SupportedFormat::Xyz,
                "mol" => SupportedFormat::Mol,
                "sdf" => SupportedFormat::Sdf,
                "mol2" => SupportedFormat::Mol2,
                "pqr" => SupportedFormat::Pqr,
                "psf" => SupportedFormat::Psf,
                "vasp" | "poscar" | "contcar" => SupportedFormat::VaspPoscar,
                "trr" => SupportedFormat::Trr,
                "dcd" => SupportedFormat::Dcd,
                "lammpstrj" | "dump" => SupportedFormat::Lammpstrj,
                "xdatcar" => SupportedFormat::Xdatcar,
                "cube" => SupportedFormat::Cube,
                "dx" => SupportedFormat::Dx,
                "mrc" | "ccp4" | "map" => SupportedFormat::Mrc,
                "phi" => SupportedFormat::Phi,
                "xsf" | "axsf" => SupportedFormat::Xsf,
                _ => SupportedFormat::Unknown,
            }
        } else {
            SupportedFormat::Unknown
        }
    }

    /// 获取特定格式的能力矩阵
    pub fn capabilities(format: SupportedFormat) -> FormatCapability {
        match format {
            SupportedFormat::Pdb => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Cif => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Gro => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Xyz => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: false,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Mol | SupportedFormat::Sdf => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: false,
                can_read_charges: true,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Mol2 => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Pqr => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Psf => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: false,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::VaspPoscar => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Trr
            | SupportedFormat::Dcd
            | SupportedFormat::Lammpstrj
            | SupportedFormat::Xdatcar => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Cube => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Dx | SupportedFormat::Mrc | SupportedFormat::Phi => FormatCapability {
                can_read_atoms: false,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Xsf => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Unknown => FormatCapability {
                can_read_atoms: false,
                can_read_bonds: false,
                can_read_cell: false,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
        }
    }
}

/// 将任意已解析的 `Molecule` 流式分批馈入 `molnova_io::streaming::AtomBatchSink`（含进度回调与取消检查）
pub fn feed_molecule_to_sink(
    mol: &Molecule,
    path: &Path,
    source_sha256: String,
    sink: &mut dyn AtomBatchSink,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64),
) -> Result<ParseSummary, ImportError> {
    const BATCH_SIZE: usize = 4096;
    let total = mol.atoms.len();
    let mut emitted = 0u64;

    for chunk_start in (0..total).step_by(BATCH_SIZE) {
        if cancel.load(Ordering::Relaxed) {
            return Err(ImportError::Cancelled {
                path: path.display().to_string(),
            });
        }
        let chunk_end = (chunk_start + BATCH_SIZE).min(total);
        let mut batch = AtomBatch {
            atoms: Vec::with_capacity(chunk_end - chunk_start),
        };
        for i in chunk_start..chunk_end {
            let res_key = mol.residues.get(mol.atoms.residue_indices[i]);
            let chain_id = mol
                .chains
                .get(mol.atoms.chain_indices[i])
                .unwrap_or("A")
                .to_string();
            let atom_name = mol
                .atom_names
                .get(mol.atoms.name_indices[i])
                .unwrap_or("X")
                .to_string();
            let elem = mol.atoms.elements[i];
            let serial_str = format!("{:>5}", (i + 1) % 100_000);
            let mut raw_serial = [b' '; 5];
            raw_serial.copy_from_slice(&serial_str.as_bytes()[..5]);
            batch.atoms.push(ParsedAtomRecord {
                raw_serial,
                name: atom_name,
                altloc: ' ',
                res_name: res_key
                    .map(|r| r.res_name.clone())
                    .unwrap_or_else(|| "MOL".to_string()),
                chain_id,
                res_seq: res_key.map(|r| r.res_seq).unwrap_or(1),
                icode: res_key.map(|r| r.icode).unwrap_or(' '),
                position: PositionAngstrom([
                    mol.atoms.positions[i * 3],
                    mol.atoms.positions[i * 3 + 1],
                    mol.atoms.positions[i * 3 + 2],
                ]),
                velocity_nm_ps: None,
                element: elem,
                raw_element_symbol: String::new(),
            });
        }
        emitted += batch.atoms.len() as u64;
        sink.push_batch(batch).map_err(|e| ImportError::Parse {
            format: SupportedFormat::Unknown,
            message: e.to_string(),
        })?;
        on_progress(emitted);
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ImportError::Cancelled {
            path: path.display().to_string(),
        });
    }

    let meta = SourceMeta {
        path: path.display().to_string(),
        source_sha256,
        cell: mol.cell,
        title: mol.name.clone(),
        conect_lines: Vec::new(),
    };
    sink.finish(meta).map_err(|e| ImportError::Parse {
        format: SupportedFormat::Unknown,
        message: e.to_string(),
    })
}

struct CancellableForwardSink<'a> {
    inner: &'a mut dyn AtomBatchSink,
    cancel: &'a AtomicBool,
    on_progress: &'a mut dyn FnMut(u64),
    count: u64,
}

impl AtomBatchSink for CancellableForwardSink<'_> {
    fn push_batch(&mut self, batch: AtomBatch) -> molnova_io::ParseResult<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(molnova_io::ParseError::Malformed {
                format: "import",
                line: 0,
                field: "cancelled".to_string(),
                message: "import cancelled by user".to_string(),
            });
        }
        self.count += batch.atoms.len() as u64;
        self.inner.push_batch(batch)?;
        (self.on_progress)(self.count);
        Ok(())
    }

    fn finish(&mut self, source: SourceMeta) -> molnova_io::ParseResult<ParseSummary> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(molnova_io::ParseError::Malformed {
                format: "import",
                line: 0,
                field: "cancelled".to_string(),
                message: "import cancelled by user".to_string(),
            });
        }
        self.inner.finish(source)
    }
}

/// P6-01 统一流式结构导入适配器：魔数/内容探测 -> 路由解析器 -> 馈入 `AtomBatchSink`（带进度与取消）
pub fn import_to_atom_batch_sink(
    path: &Path,
    sink: &mut dyn AtomBatchSink,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64),
) -> Result<(FormatId, ParseSummary), ImportError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ImportError::Cancelled {
            path: path.display().to_string(),
        });
    }
    let format = FormatRegistry::detect_file(path)?;
    if format == SupportedFormat::Unknown {
        return Err(ImportError::UnsupportedFormat {
            path: path.display().to_string(),
            supported_list: FormatRegistry::supported_formats_summary(),
        });
    }

    match format {
        SupportedFormat::Pdb => {
            let mut fwd = CancellableForwardSink {
                inner: sink,
                cancel,
                on_progress,
                count: 0,
            };
            let summary = parse_pdb(path, &ParseOptions::default(), &mut fwd).map_err(|e| {
                if cancel.load(Ordering::Relaxed) {
                    ImportError::Cancelled {
                        path: path.display().to_string(),
                    }
                } else {
                    ImportError::Parse {
                        format,
                        message: e.to_string(),
                    }
                }
            })?;
            Ok((format, summary))
        }
        SupportedFormat::Gro => {
            let mut fwd = CancellableForwardSink {
                inner: sink,
                cancel,
                on_progress,
                count: 0,
            };
            let summary = parse_gro(path, &ParseOptions::default(), &mut fwd).map_err(|e| {
                if cancel.load(Ordering::Relaxed) {
                    ImportError::Cancelled {
                        path: path.display().to_string(),
                    }
                } else {
                    ImportError::Parse {
                        format,
                        message: e.to_string(),
                    }
                }
            })?;
            Ok((format, summary))
        }
        SupportedFormat::Cif
        | SupportedFormat::Xyz
        | SupportedFormat::Mol
        | SupportedFormat::Sdf
        | SupportedFormat::Mol2
        | SupportedFormat::Pqr
        | SupportedFormat::VaspPoscar => {
            let text = molnova_io::guard::read_text_file_bounded(
                path,
                molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
            )
            .map_err(|e| ImportError::Parse {
                format,
                message: e.to_string(),
            })?;
            let mut hasher = Sha256::new();
            hasher.update(text.as_bytes());
            let sha = hasher.finalize_hex();
            let mol = match format {
                SupportedFormat::Cif => parse_cif(&text),
                SupportedFormat::Xyz => parse_xyz(&text),
                SupportedFormat::Mol | SupportedFormat::Sdf => parse_mol_sdf(&text)
                    .and_then(|mut v| v.drain(..1).next().ok_or(CompatError::EmptyContent)),
                SupportedFormat::Mol2 => parse_mol2(&text),
                SupportedFormat::Pqr => parse_pqr(&text).map(|p| p.molecule),
                SupportedFormat::VaspPoscar => parse_vasp(&text).map(|v| v.molecule),
                _ => unreachable!(),
            }
            .map_err(|e| ImportError::Parse {
                format,
                message: e.to_string(),
            })?;
            let summary = feed_molecule_to_sink(&mol, path, sha, sink, cancel, on_progress)?;
            Ok((format, summary))
        }
        _ => Err(ImportError::UnsupportedFormat {
            path: path.display().to_string(),
            supported_list: format!(
                "{} detected (non-atomic/specialized format; use dedicated trajectory/volume/topology reader). All supported: {}",
                format.name(),
                FormatRegistry::supported_formats_summary()
            ),
        }),
    }
}

/// 统一加载完整 `Molecule`（完整保留 `.mol2`/`.sdf`/`.cif` 显式多重键与晶胞，同时支持 `.pdb`/`.gro` 大文件流式取消）
pub fn import_molecule_cancellable(
    path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64),
) -> Result<(FormatId, Molecule), ImportError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ImportError::Cancelled {
            path: path.display().to_string(),
        });
    }
    let format = FormatRegistry::detect_file(path)?;
    match format {
        SupportedFormat::Pdb | SupportedFormat::Gro => {
            let mut sink = molnova_io::streaming::MoleculeSink::new();
            let (_fmt, _sum) = import_to_atom_batch_sink(path, &mut sink, cancel, on_progress)?;
            Ok((format, sink.molecule))
        }
        SupportedFormat::Cif
        | SupportedFormat::Xyz
        | SupportedFormat::Mol
        | SupportedFormat::Sdf
        | SupportedFormat::Mol2
        | SupportedFormat::Pqr
        | SupportedFormat::VaspPoscar => {
            let text = molnova_io::guard::read_text_file_bounded(
                path,
                molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
            )
            .map_err(|e| ImportError::Parse {
                format,
                message: e.to_string(),
            })?;
            if cancel.load(Ordering::Relaxed) {
                return Err(ImportError::Cancelled {
                    path: path.display().to_string(),
                });
            }
            let mol = match format {
                SupportedFormat::Cif => parse_cif(&text),
                SupportedFormat::Xyz => parse_xyz(&text),
                SupportedFormat::Mol | SupportedFormat::Sdf => parse_mol_sdf(&text)
                    .and_then(|mut v| v.drain(..1).next().ok_or(CompatError::EmptyContent)),
                SupportedFormat::Mol2 => parse_mol2(&text),
                SupportedFormat::Pqr => parse_pqr(&text).map(|p| p.molecule),
                SupportedFormat::VaspPoscar => parse_vasp(&text).map(|v| v.molecule),
                _ => unreachable!(),
            }
            .map_err(|e| ImportError::Parse {
                format,
                message: e.to_string(),
            })?;
            on_progress(mol.atoms.len() as u64);
            Ok((format, mol))
        }
        SupportedFormat::Unknown => Err(ImportError::UnsupportedFormat {
            path: path.display().to_string(),
            supported_list: FormatRegistry::supported_formats_summary(),
        }),
        _ => Err(ImportError::UnsupportedFormat {
            path: path.display().to_string(),
            supported_list: format!(
                "{} detected (specialized trajectory/volume/topology format). All supported: {}",
                format.name(),
                FormatRegistry::supported_formats_summary()
            ),
        }),
    }
}
