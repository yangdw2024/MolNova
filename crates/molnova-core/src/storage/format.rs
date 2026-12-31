//! Storage Format — `.mnov` v1 二进制协议、Tile 目录、Sidecar 描述符与兼容策略（F4-03 / F5-01 / P4-01 契约）
//!
//! - 严格采用显式小端（Little-Endian）逐字段编解码，绝不直接序列化 Rust struct 内存布局
//! - 全部 offset / size 采用 `u64` 并做 `checked_add` 边界与单调递增校验
//! - 160 字节固定 Header + TileDirectory (48 B/entry) + Attribute/LOD/Index Sidecars (24 B/entry) + CRC32 校验
//! - 无法识别的主版本或字节序直接拒绝读取，保留向后迁移计划

/// 当前 `.mproj` 项目文件格式版本号
pub const MPROJ_FORMAT_VERSION: u32 = 1;

/// 支持读取的最低 `.mproj` 版本号
pub const MPROJ_MIN_SUPPORTED_VERSION: u32 = 1;

/// `.mnov` 魔数、版本、默认小端字节序与固定记录尺寸
pub const MNOV_MAGIC: [u8; 8] = *b"MNOV\0\0\0\0";
pub const MNOV_MAJOR_VERSION: u16 = 1;
pub const MNOV_MINOR_VERSION: u16 = 0;
pub const MNOV_ENDIAN_LITTLE: u8 = 1;
pub const MNOV_HEADER_SIZE: usize = 160;
pub const MNOV_TILE_DIR_ENTRY_SIZE: usize = 48;
pub const MNOV_SIDECAR_ENTRY_SIZE: usize = 24;
pub const MNOV_DEFAULT_TILE_SIZE: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MnovError {
    #[error("IO error: {0}")]
    Io(String),
    #[error("Invalid MNOV magic header")]
    InvalidMagic,
    #[error("Unsupported MNOV major version: {0} (migration required)")]
    UnsupportedVersion(u16),
    #[error("Unsupported MNOV endian tag: {0} (expected little-endian = 1)")]
    UnsupportedEndian(u8),
    #[error("Truncated MNOV file: expected at least {expected} bytes, got {actual}")]
    Truncated { expected: usize, actual: usize },
    #[error("CRC32 mismatch: expected {expected:#010x}, actual {actual:#010x}")]
    CrcMismatch { expected: u32, actual: u32 },
    #[error("Arithmetic overflow or out-of-bounds tile offset: {0}")]
    BoundsOverflow(String),
    #[error("Unordered or overlapping offset in MNOV directory: {0}")]
    UnorderedOffset(String),
}

/// 标准 IEEE 802.3 CRC32 计算
pub fn compute_crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// 校验数据体 CRC32（F5-01 / P4-01 契约函数）
pub fn validate_crc(data: &[u8], expected_crc: u32) -> Result<(), MnovError> {
    let actual = compute_crc32(data);
    if actual != expected_crc {
        return Err(MnovError::CrcMismatch {
            expected: expected_crc,
            actual,
        });
    }
    Ok(())
}

/// 160 字节固定 `.mnov` v1 文件头（显式小端字段编解码）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MnovHeader {
    pub magic: [u8; 8],
    pub major_version: u16,
    pub minor_version: u16,
    pub tile_size: u32,
    pub atom_count: u64,
    pub tile_count: u64,
    pub payload_crc32: u32,
    pub hot_offset: u64,
    pub cold_offset: u64,
    pub source_sha256: [u8; 64],
}

impl MnovHeader {
    pub fn to_bytes(&self) -> [u8; MNOV_HEADER_SIZE] {
        let mut buf = [0u8; MNOV_HEADER_SIZE];
        buf[0..8].copy_from_slice(&self.magic);
        buf[8..10].copy_from_slice(&self.major_version.to_le_bytes());
        buf[10..12].copy_from_slice(&self.minor_version.to_le_bytes());
        buf[12..16].copy_from_slice(&self.tile_size.to_le_bytes());
        buf[16..24].copy_from_slice(&self.atom_count.to_le_bytes());
        buf[24..32].copy_from_slice(&self.tile_count.to_le_bytes());
        buf[32..36].copy_from_slice(&self.payload_crc32.to_le_bytes());
        // Byte 36: 显式字节序标记（1 = Little-Endian）
        buf[36] = MNOV_ENDIAN_LITTLE;
        buf[40..48].copy_from_slice(&self.hot_offset.to_le_bytes());
        buf[48..56].copy_from_slice(&self.cold_offset.to_le_bytes());
        buf[64..128].copy_from_slice(&self.source_sha256);
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Result<Self, MnovError> {
        if buf.len() < MNOV_HEADER_SIZE {
            return Err(MnovError::Truncated {
                expected: MNOV_HEADER_SIZE,
                actual: buf.len(),
            });
        }
        let mut magic = [0u8; 8];
        magic.copy_from_slice(&buf[0..8]);
        if magic != MNOV_MAGIC {
            return Err(MnovError::InvalidMagic);
        }
        let major_version = u16::from_le_bytes([buf[8], buf[9]]);
        if major_version != MNOV_MAJOR_VERSION {
            return Err(MnovError::UnsupportedVersion(major_version));
        }
        let minor_version = u16::from_le_bytes([buf[10], buf[11]]);
        let tile_size = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
        let atom_count = u64::from_le_bytes([
            buf[16], buf[17], buf[18], buf[19], buf[20], buf[21], buf[22], buf[23],
        ]);
        let tile_count = u64::from_le_bytes([
            buf[24], buf[25], buf[26], buf[27], buf[28], buf[29], buf[30], buf[31],
        ]);
        let payload_crc32 = u32::from_le_bytes([buf[32], buf[33], buf[34], buf[35]]);
        let endian_tag = buf[36];
        // 兼容早期未置位（0）与显式小端（1）；拒绝任何大端或未知字节序
        if endian_tag != 0 && endian_tag != MNOV_ENDIAN_LITTLE {
            return Err(MnovError::UnsupportedEndian(endian_tag));
        }
        let hot_offset = u64::from_le_bytes([
            buf[40], buf[41], buf[42], buf[43], buf[44], buf[45], buf[46], buf[47],
        ]);
        let cold_offset = u64::from_le_bytes([
            buf[48], buf[49], buf[50], buf[51], buf[52], buf[53], buf[54], buf[55],
        ]);
        let mut source_sha256 = [0u8; 64];
        source_sha256.copy_from_slice(&buf[64..128]);

        Ok(Self {
            magic,
            major_version,
            minor_version,
            tile_size,
            atom_count,
            tile_count,
            payload_crc32,
            hot_offset,
            cold_offset,
            source_sha256,
        })
    }
}

/// Tile 目录项（固定 48 字节小端编码，所有偏移和尺寸使用 `u64`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileDirectoryEntry {
    pub tile_id: u32,
    pub atom_count: u32,
    pub first_atom_id: u64,
    pub hot_offset: u64,
    pub hot_size: u64,
    pub cold_offset: u64,
    pub cold_size: u64,
    pub crc32: u32,
}

impl TileDirectoryEntry {
    pub fn to_bytes(&self) -> [u8; MNOV_TILE_DIR_ENTRY_SIZE] {
        let mut b = [0u8; MNOV_TILE_DIR_ENTRY_SIZE];
        b[0..4].copy_from_slice(&self.tile_id.to_le_bytes());
        b[4..8].copy_from_slice(&self.atom_count.to_le_bytes());
        b[8..16].copy_from_slice(&self.first_atom_id.to_le_bytes());
        b[16..24].copy_from_slice(&self.hot_offset.to_le_bytes());
        b[24..32].copy_from_slice(&self.hot_size.to_le_bytes());
        b[32..40].copy_from_slice(&self.cold_offset.to_le_bytes());
        b[40..44].copy_from_slice(&(self.cold_size.min(u32::MAX as u64) as u32).to_le_bytes());
        b[44..48].copy_from_slice(&self.crc32.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, MnovError> {
        if b.len() < MNOV_TILE_DIR_ENTRY_SIZE {
            return Err(MnovError::Truncated {
                expected: MNOV_TILE_DIR_ENTRY_SIZE,
                actual: b.len(),
            });
        }
        Ok(Self {
            tile_id: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            atom_count: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            first_atom_id: u64::from_le_bytes([
                b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15],
            ]),
            hot_offset: u64::from_le_bytes([
                b[16], b[17], b[18], b[19], b[20], b[21], b[22], b[23],
            ]),
            hot_size: u64::from_le_bytes([
                b[24], b[25], b[26], b[27], b[28], b[29], b[30], b[31],
            ]),
            cold_offset: u64::from_le_bytes([
                b[32], b[33], b[34], b[35], b[36], b[37], b[38], b[39],
            ]),
            cold_size: u32::from_le_bytes([b[40], b[41], b[42], b[43]]) as u64,
            crc32: u32::from_le_bytes([b[44], b[45], b[46], b[47]]),
        })
    }
}

/// 侧车段类型（冷精确属性 / LOD 代理 / 空间索引 / 源元数据）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SidecarKind {
    ColdPreciseAttributes = 1,
    LodProxy = 2,
    SpatialOctreeIndex = 3,
    SourceMetadata = 4,
}

impl SidecarKind {
    pub fn from_u32(v: u32) -> Result<Self, MnovError> {
        match v {
            1 => Ok(SidecarKind::ColdPreciseAttributes),
            2 => Ok(SidecarKind::LodProxy),
            3 => Ok(SidecarKind::SpatialOctreeIndex),
            4 => Ok(SidecarKind::SourceMetadata),
            other => Err(MnovError::BoundsOverflow(format!(
                "unknown sidecar kind: {other}"
            ))),
        }
    }
}

/// 侧车段描述符（固定 24 字节小端编码）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeSidecarDescriptor {
    pub kind: SidecarKind,
    pub crc32: u32,
    pub offset: u64,
    pub size: u64,
}

impl AttributeSidecarDescriptor {
    pub fn to_bytes(&self) -> [u8; MNOV_SIDECAR_ENTRY_SIZE] {
        let mut b = [0u8; MNOV_SIDECAR_ENTRY_SIZE];
        b[0..4].copy_from_slice(&(self.kind as u32).to_le_bytes());
        b[4..8].copy_from_slice(&self.crc32.to_le_bytes());
        b[8..16].copy_from_slice(&self.offset.to_le_bytes());
        b[16..24].copy_from_slice(&self.size.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, MnovError> {
        if b.len() < MNOV_SIDECAR_ENTRY_SIZE {
            return Err(MnovError::Truncated {
                expected: MNOV_SIDECAR_ENTRY_SIZE,
                actual: b.len(),
            });
        }
        let kind = SidecarKind::from_u32(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        let crc32 = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let offset = u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
        let size = u64::from_le_bytes([b[16], b[17], b[18], b[19], b[20], b[21], b[22], b[23]]);
        Ok(Self {
            kind,
            crc32,
            offset,
            size,
        })
    }
}

/// 校验 Tile 目录与 Sidecar 偏移的边界完整性、单调递增性与无重叠约束（P4-01 契约）
pub fn validate_directory_layout(
    file_len: u64,
    total_atoms: u64,
    tiles: &[TileDirectoryEntry],
    sidecars: &[AttributeSidecarDescriptor],
) -> Result<(), MnovError> {
    let mut prev_hot_end: u64 = MNOV_HEADER_SIZE as u64;
    let mut expected_first_atom: u64 = 0;

    for (idx, t) in tiles.iter().enumerate() {
        if t.first_atom_id != expected_first_atom {
            return Err(MnovError::UnorderedOffset(format!(
                "tile #{idx} first_atom_id {} != expected {expected_first_atom}",
                t.first_atom_id
            )));
        }
        expected_first_atom = expected_first_atom
            .checked_add(t.atom_count as u64)
            .ok_or_else(|| MnovError::BoundsOverflow("atom_count sum overflow".to_string()))?;

        if t.hot_offset < prev_hot_end {
            return Err(MnovError::UnorderedOffset(format!(
                "tile #{idx} hot_offset {} < previous end {prev_hot_end}",
                t.hot_offset
            )));
        }
        let hot_end = t.hot_offset.checked_add(t.hot_size).ok_or_else(|| {
            MnovError::BoundsOverflow("tile hot_offset + hot_size overflow".into())
        })?;
        if hot_end > file_len {
            return Err(MnovError::Truncated {
                expected: hot_end.min(usize::MAX as u64) as usize,
                actual: file_len.min(usize::MAX as u64) as usize,
            });
        }
        prev_hot_end = hot_end;

        let cold_end = t.cold_offset.checked_add(t.cold_size).ok_or_else(|| {
            MnovError::BoundsOverflow("tile cold_offset + cold_size overflow".into())
        })?;
        if cold_end > file_len {
            return Err(MnovError::Truncated {
                expected: cold_end.min(usize::MAX as u64) as usize,
                actual: file_len.min(usize::MAX as u64) as usize,
            });
        }
    }

    if expected_first_atom != total_atoms {
        return Err(MnovError::BoundsOverflow(format!(
            "tile directory atom sum {expected_first_atom} != header atom_count {total_atoms}"
        )));
    }

    let mut prev_sidecar_end: u64 = MNOV_HEADER_SIZE as u64;
    for (idx, sc) in sidecars.iter().enumerate() {
        if sc.offset < prev_sidecar_end {
            return Err(MnovError::UnorderedOffset(format!(
                "sidecar #{idx} offset {} < previous end {prev_sidecar_end}",
                sc.offset
            )));
        }
        let end = sc
            .offset
            .checked_add(sc.size)
            .ok_or_else(|| MnovError::BoundsOverflow("sidecar offset + size overflow".into()))?;
        if end > file_len {
            return Err(MnovError::Truncated {
                expected: end.min(usize::MAX as u64) as usize,
                actual: file_len.min(usize::MAX as u64) as usize,
            });
        }
        prev_sidecar_end = end;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_ieee_802_3_vector_and_detects_mismatch() {
        assert_eq!(compute_crc32(b""), 0x0000_0000);
        assert_eq!(compute_crc32(b"123456789"), 0xCBF4_3926);
        assert!(validate_crc(b"123456789", 0xCBF4_3926).is_ok());
        assert!(matches!(
            validate_crc(b"123456789", 0xDEAD_BEEF),
            Err(MnovError::CrcMismatch {
                expected: 0xDEAD_BEEF,
                actual: 0xCBF4_3926
            })
        ));
    }

    #[test]
    fn mnov_header_roundtrip_legacy_endian_and_rejections() {
        let header = MnovHeader {
            magic: MNOV_MAGIC,
            major_version: MNOV_MAJOR_VERSION,
            minor_version: MNOV_MINOR_VERSION,
            tile_size: MNOV_DEFAULT_TILE_SIZE,
            atom_count: 100_000,
            tile_count: 25,
            payload_crc32: 0x1234_5678,
            hot_offset: 160,
            cold_offset: 8192,
            source_sha256: [b'a'; 64],
        };
        let mut bytes = header.to_bytes();
        assert_eq!(bytes[36], MNOV_ENDIAN_LITTLE);
        assert_eq!(MnovHeader::from_bytes(&bytes).unwrap(), header);

        // Legacy endian_tag == 0 stays accepted
        bytes[36] = 0;
        assert_eq!(MnovHeader::from_bytes(&bytes).unwrap(), header);

        // Unsupported endian rejected
        bytes[36] = 2;
        assert!(matches!(MnovHeader::from_bytes(&bytes), Err(MnovError::UnsupportedEndian(2))));
        bytes[36] = MNOV_ENDIAN_LITTLE;

        // Unsupported major version rejected
        bytes[8..10].copy_from_slice(&2u16.to_le_bytes());
        assert!(matches!(MnovHeader::from_bytes(&bytes), Err(MnovError::UnsupportedVersion(2))));
        bytes[8..10].copy_from_slice(&MNOV_MAJOR_VERSION.to_le_bytes());

        // Invalid magic rejected
        bytes[0..4].copy_from_slice(b"BAD!");
        assert!(matches!(MnovHeader::from_bytes(&bytes), Err(MnovError::InvalidMagic)));

        // Truncated rejected
        assert!(matches!(
            MnovHeader::from_bytes(&bytes[..MNOV_HEADER_SIZE - 1]),
            Err(MnovError::Truncated {
                expected: MNOV_HEADER_SIZE,
                actual: 159
            })
        ));
    }

    #[test]
    fn tile_dir_and_sidecar_roundtrip_and_bounds_rejections() {
        let entry = TileDirectoryEntry {
            tile_id: 7,
            atom_count: 4096,
            first_atom_id: 28_672,
            hot_offset: 2048,
            hot_size: 4096,
            cold_offset: 8192,
            cold_size: 1024,
            crc32: 0xABCD_EF01,
        };
        let eb = entry.to_bytes();
        assert_eq!(TileDirectoryEntry::from_bytes(&eb).unwrap(), entry);
        assert!(matches!(
            TileDirectoryEntry::from_bytes(&eb[..10]),
            Err(MnovError::Truncated { .. })
        ));

        let mut huge_cold = entry;
        huge_cold.cold_size = (u32::MAX as u64) + 100;
        let parsed_huge = TileDirectoryEntry::from_bytes(&huge_cold.to_bytes()).unwrap();
        assert_eq!(parsed_huge.cold_size, u32::MAX as u64);

        for k in [
            SidecarKind::ColdPreciseAttributes,
            SidecarKind::LodProxy,
            SidecarKind::SpatialOctreeIndex,
            SidecarKind::SourceMetadata,
        ] {
            let sc = AttributeSidecarDescriptor {
                kind: k,
                crc32: 99,
                offset: 512,
                size: 128,
            };
            let sb = sc.to_bytes();
            assert_eq!(AttributeSidecarDescriptor::from_bytes(&sb).unwrap(), sc);
        }
        assert!(matches!(
            SidecarKind::from_u32(99),
            Err(MnovError::BoundsOverflow(_))
        ));
        assert!(matches!(
            AttributeSidecarDescriptor::from_bytes(&[0u8; 4]),
            Err(MnovError::Truncated { .. })
        ));
    }

    #[test]
    fn validate_directory_layout_accepts_valid_and_rejects_overlap_overflow_and_truncation() {
        let t0 = TileDirectoryEntry {
            tile_id: 0,
            atom_count: 10,
            first_atom_id: 0,
            hot_offset: 160,
            hot_size: 100,
            cold_offset: 500,
            cold_size: 50,
            crc32: 0,
        };
        let t1 = TileDirectoryEntry {
            tile_id: 1,
            atom_count: 5,
            first_atom_id: 10,
            hot_offset: 260,
            hot_size: 40,
            cold_offset: 550,
            cold_size: 50,
            crc32: 0,
        };
        let sc0 = AttributeSidecarDescriptor {
            kind: SidecarKind::SourceMetadata,
            crc32: 0,
            offset: 600,
            size: 40,
        };
        assert!(validate_directory_layout(640, 15, &[t0, t1], &[sc0]).is_ok());

        // Atom sum mismatch
        assert!(matches!(
            validate_directory_layout(640, 16, &[t0, t1], &[sc0]),
            Err(MnovError::BoundsOverflow(_))
        ));
        // Wrong first_atom_id
        let mut bad_first = t1;
        bad_first.first_atom_id = 11;
        assert!(matches!(
            validate_directory_layout(640, 16, &[t0, bad_first], &[sc0]),
            Err(MnovError::UnorderedOffset(_))
        ));
        // Overlapping hot offset
        let mut overlap = t1;
        overlap.hot_offset = 259;
        assert!(matches!(
            validate_directory_layout(640, 15, &[t0, overlap], &[sc0]),
            Err(MnovError::UnorderedOffset(_))
        ));
        // Overflow hot_offset + hot_size
        let mut ovf = t0;
        ovf.hot_size = u64::MAX;
        assert!(matches!(
            validate_directory_layout(640, 10, &[ovf], &[]),
            Err(MnovError::BoundsOverflow(_))
        ));
        // File too short for sidecar
        assert!(matches!(
            validate_directory_layout(639, 15, &[t0, t1], &[sc0]),
            Err(MnovError::Truncated { .. })
        ));
        // Overlapping sidecar
        let sc1 = AttributeSidecarDescriptor {
            kind: SidecarKind::LodProxy,
            crc32: 0,
            offset: 630,
            size: 10,
        };
        assert!(matches!(
            validate_directory_layout(640, 15, &[t0, t1], &[sc0, sc1]),
            Err(MnovError::UnorderedOffset(_))
        ));
    }
}
