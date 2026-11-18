//! Units — 科学单位转换

/// 埃转纳米
pub const ANGSTROM_TO_NM: f64 = 0.1;

/// 纳米转埃
pub const NM_TO_ANGSTROM: f64 = 10.0;

/// 皮米转埃
pub const PM_TO_ANGSTROM: f64 = 0.01;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unit_conversions() {
        assert_eq!(1.0 * ANGSTROM_TO_NM, 0.1);
        assert_eq!(1.0 * NM_TO_ANGSTROM, 10.0);
    }
}
