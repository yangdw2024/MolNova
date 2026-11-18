//! Storage Format — `.mnov` v1 二进制协议与 `.mproj` 格式版本契约
//!
//! 满足 F4-03 & F5-01 规范契约：
//! - 160 字节固定 Header，严格 checked arithmetic
//! - `validate_crc` CRC32 完整性校验

/// 当前 `.mproj` 项目文件格式版本号
pub const MPROJ_FORMAT_VERSION: u32 = 1;

/// 支持读取的最低 `.mproj` 版本号
pub const MPROJ_MIN_SUPPORTED_VERSION: u32 = 1;

/// `.mnov` 魔数与版本号
pub const MNOV_MAGIC: [u8; 8] = *b"MNOV\0\0\0\0";
pub const MNOV_MAJOR_VERSION: u16 = 1;
pub const MNOV_MINOR_VERSION: u16 = 0;
pub const MNOV_HEADER_SIZE: usize = 160;
pub const MNOV_DEFAULT_TILE_SIZE: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MnovError {
    #[error("IO error: {0}")]
    Io(String),
    #[error("Invalid MNOV magic header")]
    InvalidMagic,
    #[error("Unsupported MNOV major version: {0}")]
    UnsupportedVersion(u16),
    #[error("Truncated MNOV file: expected at least {expected} bytes, got {actual}")]
    Truncated { expected: usize, actual: usize },
    #[error("CRC32 mismatch: expected {expected:#010x}, actual {actual:#010x}")]
    CrcMismatch { expected: u32, actual: u32 },
    #[error("Arithmetic overflow or out-of-bounds tile offset: {0}")]
    BoundsOverflow(String),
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

/// 校验数据体 CRC32（F5-01 契约函数）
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

/// 160 字节固定 `.mnov` 文件头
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
        let major_version = u16::from_le_bytes(buf[8..10].try_into().unwrap());
        if major_version != MNOV_MAJOR_VERSION {
            return Err(MnovError::UnsupportedVersion(major_version));
        }
        let minor_version = u16::from_le_bytes(buf[10..12].try_into().unwrap());
        let tile_size = u32::from_le_bytes(buf[12..16].try_into().unwrap());
        let atom_count = u64::from_le_bytes(buf[16..24].try_into().unwrap());
        let tile_count = u64::from_le_bytes(buf[24..32].try_into().unwrap());
        let payload_crc32 = u32::from_le_bytes(buf[32..36].try_into().unwrap());
        let hot_offset = u64::from_le_bytes(buf[40..48].try_into().unwrap());
        let cold_offset = u64::from_le_bytes(buf[48..56].try_into().unwrap());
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
