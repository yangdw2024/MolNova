//! Element — 完整 1-118 号元素周期表数据
//!
//! 数据来源说明：
//! - 原子序数与元素符号 (1..=118): IUPAC 标准元素周期表 (H..=Og)
//! - 范德华半径 (Å): Bondi (1964), Mantina et al. (2009), Alvarez (2013) 经验值及重元素外推值
//! - 共价半径 (Å): Cordero et al. (2008) / Pyykkö & Atsumi (2009) 单键共价半径
//! - 颜色 (RGB): 标准 CPK / Jmol 分子可视化配色方案
//!
//! 索引约定：`ELEMENTS[z].atomic_number == z` 对 `0..=118` 严格成立，`0` 表示 `UNKNOWN`。

use crate::atom::ElementIndex;

/// 元素定义
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Element {
    pub symbol: &'static str,
    pub name: &'static str,
    pub atomic_number: u8,
    pub color: [f32; 3],
    pub vdw_radius: f32,
    pub covalent_radius: f32,
}

/// 未知元素 (Z = 0)
pub const UNKNOWN: Element = Element {
    symbol: "??",
    name: "Unknown",
    atomic_number: 0,
    color: [1.0, 0.2, 0.8],
    vdw_radius: 1.50,
    covalent_radius: 1.00,
};

macro_rules! elem {
    ($z:expr, $sym:expr, $name:expr, $col:expr, $vdw:expr, $cov:expr) => {
        Element {
            symbol: $sym,
            name: $name,
            atomic_number: $z,
            color: $col,
            vdw_radius: $vdw,
            covalent_radius: $cov,
        }
    };
}

/// 完整 118 号元素表（索引 0 为 UNKNOWN，索引 1..=118 严格等于 atomic_number）
pub const ELEMENTS: [Element; 119] = [
    UNKNOWN,
    elem!(1, "H", "Hydrogen", [1.00, 1.00, 1.00], 1.20, 0.31),
    elem!(2, "He", "Helium", [0.85, 1.00, 1.00], 1.40, 0.28),
    elem!(3, "Li", "Lithium", [0.80, 0.50, 1.00], 1.82, 1.28),
    elem!(4, "Be", "Beryllium", [0.76, 1.00, 0.00], 1.53, 0.96),
    elem!(5, "B", "Boron", [1.00, 0.71, 0.71], 1.92, 0.84),
    elem!(6, "C", "Carbon", [0.56, 0.56, 0.56], 1.70, 0.76),
    elem!(7, "N", "Nitrogen", [0.19, 0.31, 0.97], 1.55, 0.71),
    elem!(8, "O", "Oxygen", [1.00, 0.05, 0.05], 1.52, 0.66),
    elem!(9, "F", "Fluorine", [0.56, 0.88, 0.31], 1.47, 0.57),
    elem!(10, "Ne", "Neon", [0.70, 0.89, 0.96], 1.54, 0.58),
    elem!(11, "Na", "Sodium", [0.67, 0.36, 0.95], 2.27, 1.66),
    elem!(12, "Mg", "Magnesium", [0.54, 1.00, 0.00], 1.73, 1.41),
    elem!(13, "Al", "Aluminum", [0.75, 0.65, 0.65], 1.84, 1.21),
    elem!(14, "Si", "Silicon", [0.94, 0.78, 0.63], 2.10, 1.11),
    elem!(15, "P", "Phosphorus", [1.00, 0.50, 0.00], 1.80, 1.07),
    elem!(16, "S", "Sulfur", [1.00, 1.00, 0.19], 1.80, 1.05),
    elem!(17, "Cl", "Chlorine", [0.12, 0.94, 0.12], 1.75, 1.02),
    elem!(18, "Ar", "Argon", [0.50, 0.82, 0.89], 1.88, 1.06),
    elem!(19, "K", "Potassium", [0.56, 0.25, 0.83], 2.75, 2.03),
    elem!(20, "Ca", "Calcium", [0.24, 1.00, 0.00], 2.31, 1.76),
    elem!(21, "Sc", "Scandium", [0.90, 0.90, 0.90], 2.11, 1.70),
    elem!(22, "Ti", "Titanium", [0.75, 0.76, 0.78], 2.00, 1.60),
    elem!(23, "V", "Vanadium", [0.65, 0.65, 0.67], 2.00, 1.53),
    elem!(24, "Cr", "Chromium", [0.54, 0.60, 0.78], 2.00, 1.39),
    elem!(25, "Mn", "Manganese", [0.61, 0.48, 0.78], 2.00, 1.39),
    elem!(26, "Fe", "Iron", [0.88, 0.40, 0.20], 2.04, 1.32),
    elem!(27, "Co", "Cobalt", [0.94, 0.56, 0.63], 2.00, 1.26),
    elem!(28, "Ni", "Nickel", [0.31, 0.82, 0.31], 1.63, 1.24),
    elem!(29, "Cu", "Copper", [0.78, 0.50, 0.20], 1.40, 1.32),
    elem!(30, "Zn", "Zinc", [0.49, 0.50, 0.69], 1.39, 1.22),
    elem!(31, "Ga", "Gallium", [0.76, 0.56, 0.56], 1.87, 1.22),
    elem!(32, "Ge", "Germanium", [0.40, 0.56, 0.56], 2.11, 1.20),
    elem!(33, "As", "Arsenic", [0.74, 0.50, 0.89], 1.85, 1.19),
    elem!(34, "Se", "Selenium", [1.00, 0.63, 0.00], 1.90, 1.20),
    elem!(35, "Br", "Bromine", [0.65, 0.16, 0.16], 1.85, 1.20),
    elem!(36, "Kr", "Krypton", [0.36, 0.72, 0.82], 2.02, 1.16),
    elem!(37, "Rb", "Rubidium", [0.44, 0.18, 0.69], 3.03, 2.20),
    elem!(38, "Sr", "Strontium", [0.00, 1.00, 0.00], 2.49, 1.95),
    elem!(39, "Y", "Yttrium", [0.58, 1.00, 1.00], 2.19, 1.90),
    elem!(40, "Zr", "Zirconium", [0.58, 0.88, 0.88], 2.12, 1.75),
    elem!(41, "Nb", "Niobium", [0.45, 0.76, 0.79], 2.07, 1.64),
    elem!(42, "Mo", "Molybdenum", [0.33, 0.71, 0.71], 2.09, 1.54),
    elem!(43, "Tc", "Technetium", [0.23, 0.62, 0.62], 2.09, 1.47),
    elem!(44, "Ru", "Ruthenium", [0.14, 0.56, 0.56], 2.07, 1.46),
    elem!(45, "Rh", "Rhodium", [0.04, 0.49, 0.55], 1.95, 1.42),
    elem!(46, "Pd", "Palladium", [0.00, 0.41, 0.52], 1.63, 1.39),
    elem!(47, "Ag", "Silver", [0.75, 0.75, 0.75], 1.72, 1.45),
    elem!(48, "Cd", "Cadmium", [1.00, 0.85, 0.56], 1.58, 1.44),
    elem!(49, "In", "Indium", [0.65, 0.46, 0.45], 1.93, 1.42),
    elem!(50, "Sn", "Tin", [0.40, 0.50, 0.50], 2.17, 1.39),
    elem!(51, "Sb", "Antimony", [0.62, 0.39, 0.71], 2.06, 1.39),
    elem!(52, "Te", "Tellurium", [0.83, 0.48, 0.00], 2.06, 1.38),
    elem!(53, "I", "Iodine", [0.58, 0.00, 0.58], 1.98, 1.39),
    elem!(54, "Xe", "Xenon", [0.26, 0.62, 0.69], 2.16, 1.40),
    elem!(55, "Cs", "Cesium", [0.34, 0.09, 0.56], 3.43, 2.44),
    elem!(56, "Ba", "Barium", [0.00, 0.79, 0.00], 2.68, 2.15),
    elem!(57, "La", "Lanthanum", [0.44, 0.83, 1.00], 2.40, 2.07),
    elem!(58, "Ce", "Cerium", [1.00, 1.00, 0.78], 2.35, 2.04),
    elem!(59, "Pr", "Praseodymium", [0.85, 1.00, 0.78], 2.39, 2.03),
    elem!(60, "Nd", "Neodymium", [0.78, 1.00, 0.78], 2.29, 2.01),
    elem!(61, "Pm", "Promethium", [0.64, 1.00, 0.78], 2.36, 1.99),
    elem!(62, "Sm", "Samarium", [0.56, 1.00, 0.78], 2.29, 1.98),
    elem!(63, "Eu", "Europium", [0.38, 1.00, 0.78], 2.33, 1.98),
    elem!(64, "Gd", "Gadolinium", [0.27, 1.00, 0.78], 2.37, 1.96),
    elem!(65, "Tb", "Terbium", [0.19, 1.00, 0.78], 2.21, 1.94),
    elem!(66, "Dy", "Dysprosium", [0.12, 1.00, 0.78], 2.29, 1.92),
    elem!(67, "Ho", "Holmium", [0.00, 1.00, 0.61], 2.16, 1.92),
    elem!(68, "Er", "Erbium", [0.00, 0.90, 0.46], 2.35, 1.89),
    elem!(69, "Tm", "Thulium", [0.00, 0.83, 0.32], 2.27, 1.90),
    elem!(70, "Yb", "Ytterbium", [0.00, 0.75, 0.22], 2.42, 1.87),
    elem!(71, "Lu", "Lutetium", [0.00, 0.67, 0.14], 2.21, 1.87),
    elem!(72, "Hf", "Hafnium", [0.30, 0.76, 1.00], 2.12, 1.75),
    elem!(73, "Ta", "Tantalum", [0.30, 0.65, 1.00], 2.17, 1.70),
    elem!(74, "W", "Tungsten", [0.13, 0.58, 0.84], 2.10, 1.62),
    elem!(75, "Re", "Rhenium", [0.15, 0.49, 0.67], 2.17, 1.51),
    elem!(76, "Os", "Osmium", [0.15, 0.40, 0.59], 2.16, 1.44),
    elem!(77, "Ir", "Iridium", [0.09, 0.33, 0.53], 2.02, 1.41),
    elem!(78, "Pt", "Platinum", [0.82, 0.82, 0.88], 1.75, 1.36),
    elem!(79, "Au", "Gold", [1.00, 0.82, 0.14], 1.66, 1.36),
    elem!(80, "Hg", "Mercury", [0.72, 0.72, 0.82], 1.55, 1.32),
    elem!(81, "Tl", "Thallium", [0.65, 0.33, 0.30], 1.96, 1.45),
    elem!(82, "Pb", "Lead", [0.34, 0.35, 0.38], 2.02, 1.46),
    elem!(83, "Bi", "Bismuth", [0.62, 0.31, 0.71], 2.07, 1.48),
    elem!(84, "Po", "Polonium", [0.67, 0.36, 0.00], 1.97, 1.40),
    elem!(85, "At", "Astatine", [0.46, 0.31, 0.27], 2.02, 1.50),
    elem!(86, "Rn", "Radon", [0.26, 0.51, 0.59], 2.20, 1.50),
    elem!(87, "Fr", "Francium", [0.26, 0.00, 0.40], 3.48, 2.60),
    elem!(88, "Ra", "Radium", [0.00, 0.49, 0.00], 2.83, 2.21),
    elem!(89, "Ac", "Actinium", [0.44, 0.67, 0.98], 2.47, 2.15),
    elem!(90, "Th", "Thorium", [0.00, 0.73, 1.00], 2.37, 2.06),
    elem!(91, "Pa", "Protactinium", [0.00, 0.63, 1.00], 2.43, 2.00),
    elem!(92, "U", "Uranium", [0.00, 0.56, 1.00], 2.40, 1.96),
    elem!(93, "Np", "Neptunium", [0.00, 0.50, 1.00], 2.21, 1.90),
    elem!(94, "Pu", "Plutonium", [0.00, 0.42, 1.00], 2.43, 1.87),
    elem!(95, "Am", "Americium", [0.33, 0.36, 0.95], 2.44, 1.80),
    elem!(96, "Cm", "Curium", [0.47, 0.36, 0.89], 2.45, 1.69),
    elem!(97, "Bk", "Berkelium", [0.54, 0.31, 0.89], 2.44, 1.66),
    elem!(98, "Cf", "Californium", [0.63, 0.21, 0.83], 2.45, 1.68),
    elem!(99, "Es", "Einsteinium", [0.70, 0.12, 0.83], 2.45, 1.65),
    elem!(100, "Fm", "Fermium", [0.70, 0.12, 0.73], 2.45, 1.67),
    elem!(101, "Md", "Mendelevium", [0.70, 0.05, 0.65], 2.46, 1.73),
    elem!(102, "No", "Nobelium", [0.74, 0.05, 0.53], 2.46, 1.76),
    elem!(103, "Lr", "Lawrencium", [0.78, 0.00, 0.40], 2.46, 1.61),
    elem!(104, "Rf", "Rutherfordium", [0.80, 0.00, 0.35], 2.30, 1.57),
    elem!(105, "Db", "Dubnium", [0.82, 0.00, 0.31], 2.30, 1.49),
    elem!(106, "Sg", "Seaborgium", [0.85, 0.00, 0.27], 2.30, 1.43),
    elem!(107, "Bh", "Bohrium", [0.88, 0.00, 0.22], 2.30, 1.41),
    elem!(108, "Hs", "Hassium", [0.90, 0.00, 0.18], 2.30, 1.34),
    elem!(109, "Mt", "Meitnerium", [0.92, 0.00, 0.15], 2.30, 1.29),
    elem!(110, "Ds", "Darmstadtium", [0.92, 0.00, 0.15], 2.30, 1.28),
    elem!(111, "Rg", "Roentgenium", [0.92, 0.00, 0.15], 2.30, 1.21),
    elem!(112, "Cn", "Copernicium", [0.92, 0.00, 0.15], 2.30, 1.22),
    elem!(113, "Nh", "Nihonium", [0.92, 0.00, 0.15], 2.30, 1.36),
    elem!(114, "Fl", "Flerovium", [0.92, 0.00, 0.15], 2.30, 1.43),
    elem!(115, "Mc", "Moscovium", [0.92, 0.00, 0.15], 2.30, 1.62),
    elem!(116, "Lv", "Livermorium", [0.92, 0.00, 0.15], 2.30, 1.75),
    elem!(117, "Ts", "Tennessine", [0.92, 0.00, 0.15], 2.30, 1.65),
    elem!(118, "Og", "Oganesson", [0.92, 0.00, 0.15], 2.30, 1.57),
];

impl ElementIndex {
    /// 未知元素索引 (Z = 0)
    pub const UNKNOWN: ElementIndex = ElementIndex(0);

    /// 从原子序数构造 (0 为 UNKNOWN，1..=118 为有效元素，超界归为 UNKNOWN)
    pub fn from_atomic_number(z: u8) -> Self {
        if (1..=118).contains(&z) {
            ElementIndex(z)
        } else {
            ElementIndex::UNKNOWN
        }
    }

    /// 精确从元素符号查找（大小写不敏感），返回 `Option` 以便诊断未识别符号
    pub fn from_symbol_checked(symbol: &str) -> Option<Self> {
        let s = symbol.trim();
        if s.is_empty() {
            return None;
        }
        for elem in &ELEMENTS[1..] {
            if elem.symbol.eq_ignore_ascii_case(s) {
                return Some(ElementIndex(elem.atomic_number));
            }
        }
        None
    }

    /// 从元素符号查找（未识别返回 `ElementIndex::UNKNOWN`）
    pub fn from_symbol(symbol: &str) -> Self {
        Self::from_symbol_checked(symbol).unwrap_or(ElementIndex::UNKNOWN)
    }

    /// 从 PDB 原子名称字段推断元素（仅在显式 element 列缺失时作为 fallback）
    ///
    /// 处理如 `" CA "` (C-alpha，索引0是空格) vs `"CA  "` (Calcium，左对齐两字母)、
    /// `"Cl1"`, `"H1"`, `"FE2"` 等歧义。
    pub fn from_pdb_atom_name(raw_name_4: &str) -> Option<Self> {
        let bytes = raw_name_4.as_bytes();
        // 标准 PDB 规则：若第 0 列是字母（非空格非数字），通常为两字母元素（如 "FE  ", "CL  ", "BR  "）
        let trimmed = raw_name_4.trim();
        if trimmed.is_empty() {
            return None;
        }
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() {
            let two: String = trimmed.chars().take(2).collect();
            if two.len() == 2
                && two.chars().all(|c| c.is_ascii_alphabetic())
                && let Some(idx) = Self::from_symbol_checked(&two)
            {
                return Some(idx);
            }
        }
        // 剥离前导数字后取首字母或两字母（如 "1HG1" -> H, "Cl1" -> Cl）
        let alpha_part: String = trimmed
            .chars()
            .skip_while(|c| c.is_ascii_digit())
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if alpha_part.is_empty() {
            return None;
        }
        if alpha_part.len() >= 2 {
            let two = &alpha_part[..2];
            if matches!(
                two.to_ascii_uppercase().as_str(),
                "CL" | "BR" | "FE" | "NA" | "MG" | "SI" | "ZN" | "CU" | "AL"
            ) && let Some(idx) = Self::from_symbol_checked(two)
            {
                return Some(idx);
            }
        }
        Self::from_symbol_checked(&alpha_part[..1])
    }

    /// 返回原子序数 (0 = Unknown, 1..=118)
    pub fn atomic_number(self) -> u8 {
        if (self.0 as usize) < ELEMENTS.len() {
            self.0
        } else {
            0
        }
    }

    /// O(1) 获取对应元素元数据（按 `atomic_number` 直接索引）
    pub fn element(self) -> &'static Element {
        ELEMENTS.get(self.0 as usize).unwrap_or(&UNKNOWN)
    }

    /// 获取元素信息（兼容旧调用）
    pub fn info(self) -> &'static Element {
        self.element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_118() {
        assert_eq!(ELEMENTS.len(), 119);
        assert_eq!(ELEMENTS[0].atomic_number, 0);
        for z in 1u8..=118 {
            let e = &ELEMENTS[z as usize];
            assert_eq!(e.atomic_number, z, "index mismatch at Z={z}");
            assert!(!e.symbol.is_empty());
            assert!(e.vdw_radius > 0.0);
            assert!(e.covalent_radius > 0.0);

            let idx = ElementIndex::from_symbol(e.symbol);
            assert_eq!(
                idx.atomic_number(),
                z,
                "symbol lookup failed for {}",
                e.symbol
            );
            assert_eq!(idx.element().symbol, e.symbol);
        }
        // 重点核对真实数据中的 I(53), Cl(17), F(9), S(16)
        assert_eq!(ElementIndex::from_symbol("I").atomic_number(), 53);
        assert_eq!(ElementIndex::from_symbol("Cl").atomic_number(), 17);
        assert_eq!(ElementIndex::from_symbol("CL").atomic_number(), 17);
        assert_eq!(ElementIndex::from_symbol("Og").atomic_number(), 118);
    }

    #[test]
    fn test_element_from_symbol() {
        assert_eq!(ElementIndex::from_symbol("H").element().symbol, "H");
        assert_eq!(ElementIndex::from_symbol("C").element().symbol, "C");
        assert_eq!(ElementIndex::from_symbol("I").element().symbol, "I");
        assert_eq!(ElementIndex::from_symbol("XX"), ElementIndex::UNKNOWN);
        assert_eq!(ElementIndex::from_symbol_checked("XX"), None);
    }

    #[test]
    fn test_element_properties() {
        let c = ElementIndex::from_symbol("C");
        assert_eq!(c.element().atomic_number, 6);
        assert!(c.element().vdw_radius > 1.5);
    }

    #[test]
    fn verify_f1_02_elements_and_pdb_disambiguation() {
        // 显式元素列优先级高于原子名：PDB " CA " 为 C-alpha (C), 而左对齐 "CA  " 为 Ca
        assert_eq!(
            ElementIndex::from_pdb_atom_name(" CA ")
                .unwrap()
                .element()
                .symbol,
            "C"
        );
        assert_eq!(
            ElementIndex::from_pdb_atom_name("Cl1 ")
                .unwrap()
                .element()
                .symbol,
            "Cl"
        );
        assert_eq!(
            ElementIndex::from_pdb_atom_name("1HG1")
                .unwrap()
                .element()
                .symbol,
            "H"
        );
        assert_eq!(ElementIndex::from_pdb_atom_name("   "), None);

        // 若本地存在真实 PDB，核验 77..=78 显式元素列计数与 independent_reference.json 一致
        let real_pdb = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据")
            .join("ydw-PM6-FClFCl.pdb");
        if real_pdb.is_file() {
            let content = std::fs::read_to_string(&real_pdb).unwrap();
            let mut counts = std::collections::HashMap::<u8, usize>::new();
            for line in content.lines() {
                if line.starts_with("ATOM  ") || line.starts_with("HETATM") {
                    let sym = if line.len() >= 78 {
                        line[76..78].trim()
                    } else {
                        ""
                    };
                    let idx = ElementIndex::from_symbol_checked(sym)
                        .or_else(|| ElementIndex::from_pdb_atom_name(&line[12..16]))
                        .unwrap_or(ElementIndex::UNKNOWN);
                    *counts.entry(idx.atomic_number()).or_insert(0) += 1;
                }
            }
            assert_eq!(counts.get(&53), Some(&188)); // I
            assert_eq!(counts.get(&17), Some(&150_380)); // Cl
            assert_eq!(counts.get(&16), Some(&2_550)); // S
            assert_eq!(counts.get(&6), Some(&80_692)); // C
            assert_eq!(counts.get(&1), Some(&84_664)); // H
            assert_eq!(counts.get(&9), Some(&780)); // F
            assert_eq!(counts.get(&7), Some(&1_520)); // N
            assert_eq!(counts.get(&8), Some(&780)); // O
            assert_eq!(counts.get(&0), None); // 无未知元素
        }
    }
}
