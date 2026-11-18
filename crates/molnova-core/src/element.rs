//! Element — 元素周期表数据
//!
//! 提供元素符号、原子序数、颜色、范德华半径、共价半径等数据。

use crate::atom::ElementIndex;

/// 元素定义
#[derive(Debug, Clone, Copy)]
pub struct Element {
    pub symbol: &'static str,
    pub name: &'static str,
    pub atomic_number: u8,
    pub color: [f32; 3],
    pub vdw_radius: f32,
    pub covalent_radius: f32,
}

/// 未知元素
pub const UNKNOWN: Element = Element {
    symbol: "??",
    name: "Unknown",
    atomic_number: 0,
    color: [0.5, 0.5, 0.5],
    vdw_radius: 1.5,
    covalent_radius: 1.0,
};

/// 常见元素表（前 36 号 + 常见重元素）
pub const ELEMENTS: &[Element] = &[
    UNKNOWN, // 0
    Element {
        symbol: "H",
        name: "Hydrogen",
        atomic_number: 1,
        color: [1.0, 1.0, 1.0],
        vdw_radius: 1.20,
        covalent_radius: 0.31,
    },
    Element {
        symbol: "He",
        name: "Helium",
        atomic_number: 2,
        color: [0.85, 1.0, 1.0],
        vdw_radius: 1.40,
        covalent_radius: 0.28,
    },
    Element {
        symbol: "Li",
        name: "Lithium",
        atomic_number: 3,
        color: [0.8, 0.5, 1.0],
        vdw_radius: 1.82,
        covalent_radius: 1.28,
    },
    Element {
        symbol: "Be",
        name: "Beryllium",
        atomic_number: 4,
        color: [0.76, 1.0, 0.0],
        vdw_radius: 1.53,
        covalent_radius: 0.96,
    },
    Element {
        symbol: "B",
        name: "Boron",
        atomic_number: 5,
        color: [1.0, 0.7, 0.7],
        vdw_radius: 1.92,
        covalent_radius: 0.84,
    },
    Element {
        symbol: "C",
        name: "Carbon",
        atomic_number: 6,
        color: [0.5, 0.5, 0.5],
        vdw_radius: 1.70,
        covalent_radius: 0.76,
    },
    Element {
        symbol: "N",
        name: "Nitrogen",
        atomic_number: 7,
        color: [0.0, 0.0, 1.0],
        vdw_radius: 1.55,
        covalent_radius: 0.71,
    },
    Element {
        symbol: "O",
        name: "Oxygen",
        atomic_number: 8,
        color: [1.0, 0.0, 0.0],
        vdw_radius: 1.52,
        covalent_radius: 0.66,
    },
    Element {
        symbol: "F",
        name: "Fluorine",
        atomic_number: 9,
        color: [0.7, 1.0, 0.3],
        vdw_radius: 1.47,
        covalent_radius: 0.57,
    },
    Element {
        symbol: "Ne",
        name: "Neon",
        atomic_number: 10,
        color: [0.7, 0.8, 1.0],
        vdw_radius: 1.54,
        covalent_radius: 0.58,
    },
    Element {
        symbol: "Na",
        name: "Sodium",
        atomic_number: 11,
        color: [0.7, 0.3, 1.0],
        vdw_radius: 2.27,
        covalent_radius: 1.66,
    },
    Element {
        symbol: "Mg",
        name: "Magnesium",
        atomic_number: 12,
        color: [0.4, 1.0, 0.0],
        vdw_radius: 1.73,
        covalent_radius: 1.41,
    },
    Element {
        symbol: "Al",
        name: "Aluminum",
        atomic_number: 13,
        color: [0.7, 0.7, 0.7],
        vdw_radius: 1.84,
        covalent_radius: 1.21,
    },
    Element {
        symbol: "Si",
        name: "Silicon",
        atomic_number: 14,
        color: [0.78, 0.6, 0.32],
        vdw_radius: 2.10,
        covalent_radius: 1.11,
    },
    Element {
        symbol: "P",
        name: "Phosphorus",
        atomic_number: 15,
        color: [1.0, 0.5, 0.0],
        vdw_radius: 1.80,
        covalent_radius: 1.07,
    },
    Element {
        symbol: "S",
        name: "Sulfur",
        atomic_number: 16,
        color: [1.0, 1.0, 0.2],
        vdw_radius: 1.80,
        covalent_radius: 1.05,
    },
    Element {
        symbol: "Cl",
        name: "Chlorine",
        atomic_number: 17,
        color: [0.12, 0.94, 0.12],
        vdw_radius: 1.75,
        covalent_radius: 1.02,
    },
    Element {
        symbol: "Ar",
        name: "Argon",
        atomic_number: 18,
        color: [0.5, 0.8, 1.0],
        vdw_radius: 1.88,
        covalent_radius: 0.71,
    },
    Element {
        symbol: "K",
        name: "Potassium",
        atomic_number: 19,
        color: [0.56, 0.25, 0.83],
        vdw_radius: 2.75,
        covalent_radius: 2.03,
    },
    Element {
        symbol: "Ca",
        name: "Calcium",
        atomic_number: 20,
        color: [0.24, 1.0, 0.0],
        vdw_radius: 2.31,
        covalent_radius: 1.76,
    },
    Element {
        symbol: "Fe",
        name: "Iron",
        atomic_number: 26,
        color: [0.8, 0.5, 0.2],
        vdw_radius: 2.04,
        covalent_radius: 1.32,
    },
    Element {
        symbol: "Cu",
        name: "Copper",
        atomic_number: 29,
        color: [0.7, 0.4, 0.2],
        vdw_radius: 1.40,
        covalent_radius: 1.32,
    },
    Element {
        symbol: "Zn",
        name: "Zinc",
        atomic_number: 30,
        color: [0.7, 0.7, 0.7],
        vdw_radius: 1.39,
        covalent_radius: 1.22,
    },
];

impl ElementIndex {
    /// 获取对应的元素数据
    pub fn element(&self) -> &'static Element {
        let idx = self.0 as usize;
        if idx < ELEMENTS.len() {
            &ELEMENTS[idx]
        } else {
            &UNKNOWN
        }
    }

    /// 从元素符号查找
    pub fn from_symbol(symbol: &str) -> Self {
        let upper = symbol.to_uppercase();
        for (i, e) in ELEMENTS.iter().enumerate() {
            if e.symbol.to_uppercase() == upper {
                return ElementIndex(i as u8);
            }
        }
        ElementIndex(0) // Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_element_from_symbol() {
        assert_eq!(ElementIndex::from_symbol("C").element().symbol, "C");
        assert_eq!(ElementIndex::from_symbol("Cl").element().symbol, "Cl");
        assert_eq!(ElementIndex::from_symbol("CA").element().symbol, "Ca"); // PDB style
        assert_eq!(ElementIndex::from_symbol("XX").element().symbol, "??"); // Unknown
    }

    #[test]
    fn test_element_properties() {
        let carbon = ElementIndex::from_symbol("C").element();
        assert_eq!(carbon.atomic_number, 6);
        assert!(carbon.vdw_radius > 0.0);
        assert!(carbon.covalent_radius > 0.0);
    }
}
