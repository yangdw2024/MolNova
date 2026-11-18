//! Tile — 8 字节/原子热数据分块结构
//!
//! 满足 F5-01 规范契约

/// 每个原子的 8 字节紧凑热数据（用于 GPU/高速剔除与粗略定位）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotAtom8B {
    pub q_x: i16,
    pub q_y: i16,
    pub q_z: i16,
    pub element: u8,
    pub flags: u8,
}

impl HotAtom8B {
    pub fn to_bytes(&self) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..2].copy_from_slice(&self.q_x.to_le_bytes());
        b[2..4].copy_from_slice(&self.q_y.to_le_bytes());
        b[4..6].copy_from_slice(&self.q_z.to_le_bytes());
        b[6] = self.element;
        b[7] = self.flags;
        b
    }

    pub fn from_bytes(b: &[u8; 8]) -> Self {
        Self {
            q_x: i16::from_le_bytes([b[0], b[1]]),
            q_y: i16::from_le_bytes([b[2], b[3]]),
            q_z: i16::from_le_bytes([b[4], b[5]]),
            element: b[6],
            flags: b[7],
        }
    }
}
