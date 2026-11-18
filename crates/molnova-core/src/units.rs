//! Units — 科学单位转换（内部位置统一 Å，GRO 源位置 nm、速度 nm/ps）

/// 埃转纳米
pub const ANGSTROM_TO_NM: f64 = 0.1;

/// 纳米转埃
pub const NM_TO_ANGSTROM: f64 = 10.0;

/// 皮米转埃
pub const PM_TO_ANGSTROM: f64 = 0.01;

/// 纳米转换为埃
#[inline]
pub fn nm_to_angstrom(nm: f64) -> f64 {
    nm * NM_TO_ANGSTROM
}

/// 埃转换为纳米
#[inline]
pub fn angstrom_to_nm(angstrom: f64) -> f64 {
    angstrom * ANGSTROM_TO_NM
}

/// 速度 nm/ps 转换为 Å/ps
#[inline]
pub fn velocity_nm_ps_to_angstrom_ps(v_nm_ps: f64) -> f64 {
    v_nm_ps * NM_TO_ANGSTROM
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unit_conversions() {
        assert_eq!(nm_to_angstrom(1.0), 10.0);
        assert_eq!(angstrom_to_nm(10.0), 1.0);
        assert_eq!(velocity_nm_ps_to_angstrom_ps(0.5), 5.0);
    }
}
