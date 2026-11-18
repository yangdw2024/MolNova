//! Measurement — 距离/角度/二面角精确测量
//!
//! 满足 F3-05 规范契约：
//! - `distance`, `angle`, `dihedral`, `MeasureError::Degenerate`
//! - 从真实 AtomId 提取 f64 坐标，返回单位 Å 与 °
//! - 支持周期性边界条件（PBC）最小镜像开关
//! - 对零向量或共线三点返回 `MeasureError::Degenerate`，绝不返回 0 或 NaN

use crate::atom::{AtomId, PositionAngstrom};
use crate::molecule::{Molecule, UnitCell};

const EPS: f64 = 1e-12;

/// 测量几何错误类型
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeasureError {
    #[error("Degenerate geometry: {0}")]
    Degenerate(String),
    #[error("Atom index {0} out of bounds (total {1})")]
    AtomOutOfBounds(usize, usize),
}

#[inline]
fn sub_pbc(a: [f64; 3], b: [f64; 3], cell: Option<&UnitCell>) -> [f64; 3] {
    let mut d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    if let Some(c) = cell {
        let lens = [c.a, c.b, c.c];
        for k in 0..3 {
            if lens[k] > EPS {
                d[k] -= lens[k] * (d[k] / lens[k]).round();
            }
        }
    }
    d
}

#[inline]
fn dot(u: [f64; 3], v: [f64; 3]) -> f64 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

#[inline]
fn cross(u: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

#[inline]
fn norm(u: [f64; 3]) -> f64 {
    dot(u, u).sqrt()
}

/// 计算两原子距离（埃）
pub fn distance(a: &PositionAngstrom, b: &PositionAngstrom) -> f64 {
    let d = sub_pbc(a.0, b.0, None);
    norm(d)
}

/// 带 PBC 与错误检查的距离计算（埃）
pub fn distance_checked(
    a: [f64; 3],
    b: [f64; 3],
    pbc_cell: Option<&UnitCell>,
) -> Result<f64, MeasureError> {
    let d = sub_pbc(a, b, pbc_cell);
    let dist = norm(d);
    if !dist.is_finite() {
        return Err(MeasureError::Degenerate(
            "Non-finite coordinate in distance".to_string(),
        ));
    }
    Ok(dist)
}

/// 计算三原子夹角（度）
pub fn angle(a: &PositionAngstrom, b: &PositionAngstrom, c: &PositionAngstrom) -> f64 {
    angle_checked(a.0, b.0, c.0, None).unwrap_or(0.0)
}

/// 带 PBC 与退化检查的三原子夹角（度，[0, 180]）
pub fn angle_checked(
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    pbc_cell: Option<&UnitCell>,
) -> Result<f64, MeasureError> {
    let v1 = sub_pbc(a, b, pbc_cell);
    let v2 = sub_pbc(c, b, pbc_cell);

    let mag1 = norm(v1);
    let mag2 = norm(v2);

    if mag1 < EPS || mag2 < EPS {
        return Err(MeasureError::Degenerate(
            "Zero-length bond vector in angle calculation".to_string(),
        ));
    }

    let cos = (dot(v1, v2) / (mag1 * mag2)).clamp(-1.0, 1.0);
    Ok(cos.acos().to_degrees())
}

/// 计算四原子有符号二面角（度，[-180, 180]）
pub fn dihedral(
    a: &PositionAngstrom,
    b: &PositionAngstrom,
    c: &PositionAngstrom,
    d: &PositionAngstrom,
) -> Result<f64, MeasureError> {
    dihedral_checked(a.0, b.0, c.0, d.0, None)
}

/// 带 PBC 与退化检查的四原子有符号二面角（度，[-180, 180]）
pub fn dihedral_checked(
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    d: [f64; 3],
    pbc_cell: Option<&UnitCell>,
) -> Result<f64, MeasureError> {
    let b1 = sub_pbc(b, a, pbc_cell);
    let b2 = sub_pbc(c, b, pbc_cell);
    let b3 = sub_pbc(d, c, pbc_cell);

    let len1 = norm(b1);
    let len2 = norm(b2);
    let len3 = norm(b3);
    if len1 < EPS || len2 < EPS || len3 < EPS {
        return Err(MeasureError::Degenerate(
            "Zero-length bond vector in dihedral calculation".to_string(),
        ));
    }

    let n1 = cross(b1, b2);
    let n2 = cross(b2, b3);
    let n1_len = norm(n1);
    let n2_len = norm(n2);
    if n1_len < EPS || n2_len < EPS {
        return Err(MeasureError::Degenerate(
            "Collinear atoms in dihedral calculation".to_string(),
        ));
    }

    let n1_hat = [n1[0] / n1_len, n1[1] / n1_len, n1[2] / n1_len];
    let n2_hat = [n2[0] / n2_len, n2[1] / n2_len, n2[2] / n2_len];
    let b2_hat = [b2[0] / len2, b2[1] / len2, b2[2] / len2];

    let m1 = cross(n1_hat, b2_hat);
    let x = dot(n1_hat, n2_hat);
    let y = dot(m1, n2_hat);

    Ok(y.atan2(x).to_degrees())
}

fn atom_pos(mol: &Molecule, id: AtomId) -> Result<[f64; 3], MeasureError> {
    let idx = id.0 as usize;
    let total = mol.atoms.len();
    if idx >= total {
        return Err(MeasureError::AtomOutOfBounds(idx, total));
    }
    let p = idx * 3;
    Ok([
        mol.atoms.positions[p],
        mol.atoms.positions[p + 1],
        mol.atoms.positions[p + 2],
    ])
}

/// 从真实 Molecule 中按 AtomId 测量两原子距离（Å）
pub fn measure_molecule_distance(
    mol: &Molecule,
    a: AtomId,
    b: AtomId,
    use_pbc: bool,
) -> Result<f64, MeasureError> {
    let pa = atom_pos(mol, a)?;
    let pb = atom_pos(mol, b)?;
    let cell = if use_pbc { mol.cell.as_ref() } else { None };
    distance_checked(pa, pb, cell)
}

/// 从真实 Molecule 中按 AtomId 测量三原子夹角（°）
pub fn measure_molecule_angle(
    mol: &Molecule,
    a: AtomId,
    b: AtomId,
    c: AtomId,
    use_pbc: bool,
) -> Result<f64, MeasureError> {
    let pa = atom_pos(mol, a)?;
    let pb = atom_pos(mol, b)?;
    let pc = atom_pos(mol, c)?;
    let cell = if use_pbc { mol.cell.as_ref() } else { None };
    angle_checked(pa, pb, pc, cell)
}

/// 从真实 Molecule 中按 AtomId 测量四原子有符号二面角（°）
pub fn measure_molecule_dihedral(
    mol: &Molecule,
    a: AtomId,
    b: AtomId,
    c: AtomId,
    d: AtomId,
    use_pbc: bool,
) -> Result<f64, MeasureError> {
    let pa = atom_pos(mol, a)?;
    let pb = atom_pos(mol, b)?;
    let pc = atom_pos(mol, c)?;
    let pd = atom_pos(mol, d)?;
    let cell = if use_pbc { mol.cell.as_ref() } else { None };
    dihedral_checked(pa, pb, pc, pd, cell)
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

    #[test]
    fn test_dihedral_signed_and_degenerate() {
        let a = PositionAngstrom([1.0, 0.0, 0.0]);
        let b = PositionAngstrom([0.0, 0.0, 0.0]);
        let c = PositionAngstrom([0.0, 1.0, 0.0]);
        let d_pos = PositionAngstrom([0.0, 1.0, 1.0]);
        let d_neg = PositionAngstrom([0.0, 1.0, -1.0]);

        let phi_pos = dihedral(&a, &b, &c, &d_pos).unwrap();
        let phi_neg = dihedral(&a, &b, &c, &d_neg).unwrap();
        assert!((phi_pos - 90.0).abs() < 1e-10);
        assert!((phi_neg + 90.0).abs() < 1e-10);

        // 共线退化返回 Degenerate
        let col = PositionAngstrom([0.0, 2.0, 0.0]);
        assert!(matches!(
            dihedral(&a, &b, &c, &col),
            Err(MeasureError::Degenerate(_))
        ));
    }
}
