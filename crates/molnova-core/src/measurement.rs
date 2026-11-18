//! Measurement — 距离/角度/二面角测量

use crate::atom::PositionAngstrom;

/// 计算两原子距离（埃）
pub fn distance(a: &PositionAngstrom, b: &PositionAngstrom) -> f64 {
    let dx = a.0[0] - b.0[0];
    let dy = a.0[1] - b.0[1];
    let dz = a.0[2] - b.0[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// 计算三原子夹角（度）
pub fn angle(a: &PositionAngstrom, b: &PositionAngstrom, c: &PositionAngstrom) -> f64 {
    let v1 = [a.0[0] - b.0[0], a.0[1] - b.0[1], a.0[2] - b.0[2]];
    let v2 = [c.0[0] - b.0[0], c.0[1] - b.0[1], c.0[2] - b.0[2]];

    let dot = v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2];
    let mag1 = (v1[0] * v1[0] + v1[1] * v1[1] + v1[2] * v1[2]).sqrt();
    let mag2 = (v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2]).sqrt();

    if mag1 == 0.0 || mag2 == 0.0 {
        return 0.0;
    }

    let cos = (dot / (mag1 * mag2)).clamp(-1.0, 1.0);
    cos.acos().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_distance() {
        let a = PositionAngstrom([0.0, 0.0, 0.0]);
        let b = PositionAngstrom([3.0, 4.0, 0.0]);
        assert!((distance(&a, &b) - 5.0).abs() < 1e-10);
    }

    #[test]
    fn test_angle() {
        let a = PositionAngstrom([1.0, 0.0, 0.0]);
        let b = PositionAngstrom([0.0, 0.0, 0.0]);
        let c = PositionAngstrom([-1.0, 0.0, 0.0]);
        let ang = angle(&a, &b, &c);
        assert!((ang - 180.0).abs() < 1e-10);
    }
}
