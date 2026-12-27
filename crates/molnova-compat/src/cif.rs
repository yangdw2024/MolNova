//! CIF / PDBx-mmCIF Crystallographic & Biomolecular Structure Parser
//!
//! Covers both modern structural biology (`PDBx/mmCIF` `_atom_site.*`, multi-char chain IDs,
//! first-model NMR isolation, `_cell.*`, `_struct_conn` covalent links) and crystallographic /
//! materials CIF (`_cell_length_a/b/c`, `_atom_site_fract_x/y/z`, parenthesized standard
//! uncertainties `5.4309(5)`, oxidation-state element tokens `Si4+`/`O2-`, and space-group
//! symmetry operator expansion `_space_group_symop_operation_xyz` / `_symmetry_equiv_pos_as_xyz`
//! with fractional `[0, 1)` wrapping and special-position deduplication).

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, AtomId, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::sha256::Sha256;
use std::collections::HashMap;

const MAX_CIF_ATOMS: usize = 2_000_000;
const MAX_SYMOPS: usize = 384;
const SPECIAL_POS_DEDUP_TOL_ANG: f64 = 0.15;

#[derive(Debug, Clone)]
enum CifToken {
    DataBlock(String),
    Loop,
    Tag(String),
    Value(String),
}

fn tokenize_cif(input: &str) -> Result<Vec<CifToken>, CompatError> {
    let mut tokens = Vec::new();
    let lines: Vec<&str> = input.lines().collect();
    let mut line_idx = 0usize;

    while line_idx < lines.len() {
        let raw_line = lines[line_idx];
        // Multi-line semicolon text field (`;` at column 0)
        if let Some(first_rest) = raw_line.strip_prefix(';') {
            let start_line = line_idx + 1;
            let mut block = String::from(first_rest);
            line_idx += 1;
            let mut closed = false;
            while line_idx < lines.len() {
                let l = lines[line_idx];
                if l.trim_end() == ";" || l.starts_with("; ") || l == ";" {
                    closed = true;
                    line_idx += 1;
                    break;
                }
                if !block.is_empty() {
                    block.push('\n');
                }
                block.push_str(l);
                line_idx += 1;
            }
            if !closed {
                return Err(CompatError::InvalidFormat {
                    format: "CIF",
                    line: start_line,
                    message: "unterminated semicolon multi-line text field".to_string(),
                });
            }
            tokens.push(CifToken::Value(block.trim().to_string()));
            continue;
        }

        let bytes = raw_line.as_bytes();
        let n = bytes.len();
        let mut i = 0usize;
        while i < n {
            while i < n && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= n || bytes[i] == b'#' {
                break;
            }
            if bytes[i] == b'\'' || bytes[i] == b'"' {
                let quote = bytes[i];
                let start = i + 1;
                i += 1;
                while i < n {
                    if bytes[i] == quote && (i + 1 == n || bytes[i + 1].is_ascii_whitespace()) {
                        break;
                    }
                    i += 1;
                }
                if i >= n || bytes[i] != quote {
                    return Err(CompatError::InvalidFormat {
                        format: "CIF",
                        line: line_idx + 1,
                        message: "unterminated quoted string".to_string(),
                    });
                }
                let val = raw_line[start..i].to_string();
                tokens.push(CifToken::Value(val));
                i += 1;
            } else {
                let start = i;
                while i < n && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let word = &raw_line[start..i];
                let lower = word.to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("data_") {
                    let orig_rest = &word[5..];
                    let name = if orig_rest.is_empty() {
                        rest.to_string()
                    } else {
                        orig_rest.to_string()
                    };
                    tokens.push(CifToken::DataBlock(name));
                } else if lower == "loop_" {
                    tokens.push(CifToken::Loop);
                } else if word.starts_with('_') {
                    tokens.push(CifToken::Tag(lower));
                } else {
                    tokens.push(CifToken::Value(word.to_string()));
                }
            }
        }
        line_idx += 1;
    }

    Ok(tokens)
}

#[derive(Debug, Default)]
struct CifLoop {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl CifLoop {
    fn col(&self, candidates: &[&str]) -> Option<usize> {
        for cand in candidates {
            if let Some(pos) = self.headers.iter().position(|h| h == cand) {
                return Some(pos);
            }
        }
        None
    }
}

/// Strip crystallographic uncertainty suffix such as `"5.4309(5)"` -> `"5.4309"`.
fn strip_su(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find('(')
        && trimmed.ends_with(')')
    {
        &trimmed[..idx]
    } else {
        trimmed
    }
}

fn parse_cif_f64(raw: &str, field: &str) -> Result<f64, CompatError> {
    let clean = strip_su(raw);
    let val = clean
        .parse::<f64>()
        .map_err(|_| CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: format!("invalid numeric value '{raw}' for {field}"),
        })?;
    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: format!("non-finite numeric value '{raw}' for {field}"),
        });
    }
    Ok(val)
}

fn resolve_element_symbol(type_sym: Option<&str>, label_sym: Option<&str>) -> Option<ElementIndex> {
    for cand in [type_sym, label_sym].into_iter().flatten() {
        let s = cand.trim();
        if s.is_empty() || s == "?" || s == "." {
            continue;
        }
        // Extract leading alphabetic prefix (e.g. "Fe2+" -> "Fe", "Si4+" -> "Si", "C1A" -> "C" or "Ca")
        let letters: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        if letters.is_empty() {
            continue;
        }
        // For type_symbol (e.g. "Fe2+", "Cl", "C"), try up to 2 letters first, then 1 letter.
        // For atom labels (e.g. "CA" in protein residue vs "C1"), handle carefully below.
        for len in [2usize, 1usize] {
            if letters.len() >= len {
                let sub = &letters[..len];
                if let Some(el) = lookup_element_case_insensitive(sub) {
                    return Some(el);
                }
            }
        }
    }
    None
}

fn lookup_element_case_insensitive(sym: &str) -> Option<ElementIndex> {
    if sym.eq_ignore_ascii_case("D") || sym.eq_ignore_ascii_case("T") {
        return Some(ElementIndex(1));
    }
    for el in ELEMENTS.iter().skip(1) {
        if el.symbol.eq_ignore_ascii_case(sym) {
            return Some(ElementIndex(el.atomic_number));
        }
    }
    None
}

/// 3x4 affine crystallographic symmetry operator in fractional coordinates:
/// `f_out[axis] = m[axis][0]*x + m[axis][1]*y + m[axis][2]*z + t[axis]`.
#[derive(Debug, Clone, Copy)]
struct SymOp {
    m: [[f64; 3]; 3],
    t: [f64; 3],
}

impl SymOp {
    fn identity() -> Self {
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            t: [0.0, 0.0, 0.0],
        }
    }

    fn parse(expr: &str) -> Result<Self, CompatError> {
        let parts: Vec<&str> = expr.split(',').collect();
        if parts.len() != 3 {
            return Err(CompatError::InvalidFormat {
                format: "CIF",
                line: 0,
                message: format!("symmetry operator must have 3 comma-separated components: '{expr}'"),
            });
        }
        let mut m = [[0.0f64; 3]; 3];
        let mut t = [0.0f64; 3];
        for (axis, part) in parts.iter().enumerate() {
            let compact: String = part
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if compact.is_empty() {
                return Err(CompatError::InvalidFormat {
                    format: "CIF",
                    line: 0,
                    message: format!("empty component in symmetry operator '{expr}'"),
                });
            }
            // Split into signed terms (`+x`, `-y`, `+1/2`, `-0.25`, `x`, `2*x`, etc.)
            let mut term_starts = Vec::new();
            for (idx, ch) in compact.char_indices() {
                if idx == 0 || ch == '+' || ch == '-' {
                    term_starts.push(idx);
                }
            }
            for w in 0..term_starts.len() {
                let s = term_starts[w];
                let e = if w + 1 < term_starts.len() {
                    term_starts[w + 1]
                } else {
                    compact.len()
                };
                let term = &compact[s..e];
                let (sign, body) = if let Some(r) = term.strip_prefix('+') {
                    (1.0, r)
                } else if let Some(r) = term.strip_prefix('-') {
                    (-1.0, r)
                } else {
                    (1.0, term)
                };
                if body.is_empty() {
                    continue;
                }
                if let Some(var_axis) = match body {
                    "x" => Some(0usize),
                    "y" => Some(1usize),
                    "z" => Some(2usize),
                    _ => None,
                } {
                    m[axis][var_axis] += sign;
                } else if let Some(coeff_str) = body.strip_suffix("*x").or_else(|| body.strip_suffix("x"))
                    && !coeff_str.is_empty()
                {
                    let c = parse_fraction_or_float(coeff_str, expr)?;
                    m[axis][0] += sign * c;
                } else if let Some(coeff_str) = body.strip_suffix("*y").or_else(|| body.strip_suffix("y"))
                    && !coeff_str.is_empty()
                {
                    let c = parse_fraction_or_float(coeff_str, expr)?;
                    m[axis][1] += sign * c;
                } else if let Some(coeff_str) = body.strip_suffix("*z").or_else(|| body.strip_suffix("z"))
                    && !coeff_str.is_empty()
                {
                    let c = parse_fraction_or_float(coeff_str, expr)?;
                    m[axis][2] += sign * c;
                } else {
                    let c = parse_fraction_or_float(body, expr)?;
                    t[axis] += sign * c;
                }
            }
        }
        Ok(Self { m, t })
    }

    fn apply_wrapped(&self, f: [f64; 3]) -> [f64; 3] {
        let mut out = [0.0f64; 3];
        for (axis, dst) in out.iter_mut().enumerate() {
            let v = self.m[axis][0] * f[0]
                + self.m[axis][1] * f[1]
                + self.m[axis][2] * f[2]
                + self.t[axis];
            let mut w = v.rem_euclid(1.0);
            if (1.0 - w) < 1e-6 {
                w = 0.0;
            }
            *dst = w;
        }
        out
    }
}

fn parse_fraction_or_float(s: &str, full_expr: &str) -> Result<f64, CompatError> {
    if let Some((num_s, den_s)) = s.split_once('/') {
        let num = num_s.parse::<f64>().map_err(|_| CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: format!("invalid fraction numerator in symop '{full_expr}'"),
        })?;
        let den = den_s.parse::<f64>().map_err(|_| CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: format!("invalid fraction denominator in symop '{full_expr}'"),
        })?;
        if den.abs() < 1e-12 || !num.is_finite() || !den.is_finite() {
            return Err(CompatError::InvalidFormat {
                format: "CIF",
                line: 0,
                message: format!("zero/non-finite denominator in symop '{full_expr}'"),
            });
        }
        Ok(num / den)
    } else {
        s.parse::<f64>().map_err(|_| CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: format!("invalid numeric term '{s}' in symop '{full_expr}'"),
        })
    }
}

fn fract_to_cart(cell: &UnitCell, f: [f64; 3]) -> [f64; 3] {
    let [v1, v2, v3] = cell.matrix_angstrom;
    [
        f[0] * v1[0] + f[1] * v2[0] + f[2] * v3[0],
        f[0] * v1[1] + f[1] * v2[1] + f[2] * v3[1],
        f[0] * v1[2] + f[1] * v2[2] + f[2] * v3[2],
    ]
}

fn min_image_dist_sq(cell: &UnitCell, fa: [f64; 3], fb: [f64; 3]) -> f64 {
    let mut df = [fa[0] - fb[0], fa[1] - fb[1], fa[2] - fb[2]];
    for d in &mut df {
        *d -= d.round();
    }
    let dc = fract_to_cart(cell, df);
    dc[0] * dc[0] + dc[1] * dc[1] + dc[2] * dc[2]
}

/// Check if a text prefix has clear CIF / PDBx-mmCIF structural signatures.
pub fn looks_like_cif(text: &str) -> bool {
    let trimmed = text.trim_start().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let has_data_block = lower.starts_with("data_")
        || lower.lines().take(40).any(|l| l.trim_start().starts_with("data_"));
    let has_cif_tags = lower.contains("_atom_site.")
        || lower.contains("_atom_site_")
        || lower.contains("_cell_length_a")
        || lower.contains("_cell.length_a");
    has_data_block && has_cif_tags
}

/// Parse a `.cif` or `.mmcif` text document into a normalized `Molecule`.
pub fn parse_cif(content: &str) -> Result<Molecule, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let file_sha = hasher.finalize_hex();

    let tokens = tokenize_cif(content)?;
    if tokens.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    // Parse first data block containing `_atom_site` records.
    let mut block_name = String::from("CIF_Structure");
    let mut scalars: HashMap<String, String> = HashMap::new();
    let mut loops: Vec<CifLoop> = Vec::new();
    let mut saw_atoms_in_prev_block = false;

    let mut idx = 0usize;
    while idx < tokens.len() {
        match &tokens[idx] {
            CifToken::DataBlock(name) => {
                if saw_atoms_in_prev_block {
                    break;
                }
                scalars.clear();
                loops.clear();
                if !name.is_empty() {
                    block_name = name.clone();
                }
                idx += 1;
            }
            CifToken::Tag(tag) => {
                if idx + 1 < tokens.len()
                    && let CifToken::Value(val) = &tokens[idx + 1]
                {
                    scalars.insert(tag.clone(), val.clone());
                    idx += 2;
                } else {
                    idx += 1;
                }
            }
            CifToken::Loop => {
                idx += 1;
                let mut headers = Vec::new();
                while idx < tokens.len() {
                    if let CifToken::Tag(t) = &tokens[idx] {
                        headers.push(t.clone());
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if headers.is_empty() {
                    continue;
                }
                let ncols = headers.len();
                let mut values = Vec::new();
                while idx < tokens.len() {
                    if let CifToken::Value(v) = &tokens[idx] {
                        values.push(v.clone());
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if values.len() % ncols != 0 {
                    return Err(CompatError::InvalidFormat {
                        format: "CIF",
                        line: 0,
                        message: format!(
                            "CIF loop value count ({}) is not a multiple of header count ({ncols}) for first tag '{}'",
                            values.len(),
                            headers[0]
                        ),
                    });
                }
                let mut rows = Vec::with_capacity(values.len() / ncols);
                for chunk in values.chunks_exact(ncols) {
                    rows.push(chunk.to_vec());
                }
                if headers.iter().any(|h| h.starts_with("_atom_site")) && !rows.is_empty() {
                    saw_atoms_in_prev_block = true;
                }
                loops.push(CifLoop { headers, rows });
            }
            CifToken::Value(_) => {
                idx += 1;
            }
        }
    }

    // 1. Extract optional UnitCell (`_cell.length_a` or `_cell_length_a`)
    let get_scalar_or_loop = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(v) = scalars.get(k)
                && v != "?"
                && v != "."
            {
                return Some(v.clone());
            }
            for lp in &loops {
                if let Some(c) = lp.col(&[k])
                    && let Some(r0) = lp.rows.first()
                {
                    let v = &r0[c];
                    if v != "?" && v != "." {
                        return Some(v.clone());
                    }
                }
            }
        }
        None
    };

    let cell = if let (Some(a_s), Some(b_s), Some(c_s)) = (
        get_scalar_or_loop(&["_cell.length_a", "_cell_length_a"]),
        get_scalar_or_loop(&["_cell.length_b", "_cell_length_b"]),
        get_scalar_or_loop(&["_cell.length_c", "_cell_length_c"]),
    ) {
        let a = parse_cif_f64(&a_s, "_cell.length_a")?;
        let b = parse_cif_f64(&b_s, "_cell.length_b")?;
        let c = parse_cif_f64(&c_s, "_cell.length_c")?;
        let alpha = get_scalar_or_loop(&["_cell.angle_alpha", "_cell_angle_alpha"])
            .map(|s| parse_cif_f64(&s, "_cell.angle_alpha"))
            .transpose()?
            .unwrap_or(90.0);
        let beta = get_scalar_or_loop(&["_cell.angle_beta", "_cell_angle_beta"])
            .map(|s| parse_cif_f64(&s, "_cell.angle_beta"))
            .transpose()?
            .unwrap_or(90.0);
        let gamma = get_scalar_or_loop(&["_cell.angle_gamma", "_cell_angle_gamma"])
            .map(|s| parse_cif_f64(&s, "_cell.angle_gamma"))
            .transpose()?
            .unwrap_or(90.0);
        // PDBx/mmCIF files of non-crystalline NMR structures sometimes write dummy `1.0 1.0 1.0` cells.
        if (a - 1.0).abs() < 1e-6 && (b - 1.0).abs() < 1e-6 && (c - 1.0).abs() < 1e-6 {
            None
        } else {
            let uc = UnitCell::from_pdb_cryst1(a, b, c, alpha, beta, gamma).ok_or_else(|| {
                CompatError::InvalidFormat {
                    format: "CIF",
                    line: 0,
                    message: format!(
                        "singular or non-physical CIF unit cell: a={a}, b={b}, c={c}, alpha={alpha}, beta={beta}, gamma={gamma}"
                    ),
                }
            })?;
            Some(uc)
        }
    } else {
        None
    };

    // 2. Locate `_atom_site` loop
    let atom_loop = loops
        .iter()
        .find(|lp| {
            lp.headers
                .iter()
                .any(|h| h.starts_with("_atom_site.") || h.starts_with("_atom_site_"))
                && (lp.col(&["_atom_site.cartn_x", "_atom_site_cartn_x"]).is_some()
                    || lp.col(&["_atom_site.fract_x", "_atom_site_fract_x"]).is_some())
        })
        .ok_or(CompatError::EmptyContent)?;

    if atom_loop.rows.is_empty() {
        return Err(CompatError::EmptyContent);
    }
    if atom_loop.rows.len() > MAX_CIF_ATOMS {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "CIF atom row count {} exceeds safety limit {MAX_CIF_ATOMS}",
            atom_loop.rows.len()
        )));
    }

    let col_cart_x = atom_loop.col(&["_atom_site.cartn_x", "_atom_site_cartn_x"]);
    let col_cart_y = atom_loop.col(&["_atom_site.cartn_y", "_atom_site_cartn_y"]);
    let col_cart_z = atom_loop.col(&["_atom_site.cartn_z", "_atom_site_cartn_z"]);
    let col_fract_x = atom_loop.col(&["_atom_site.fract_x", "_atom_site_fract_x"]);
    let col_fract_y = atom_loop.col(&["_atom_site.fract_y", "_atom_site_fract_y"]);
    let col_fract_z = atom_loop.col(&["_atom_site.fract_z", "_atom_site_fract_z"]);

    let use_cartesian = col_cart_x.is_some() && col_cart_y.is_some() && col_cart_z.is_some();
    let use_fractional =
        !use_cartesian && col_fract_x.is_some() && col_fract_y.is_some() && col_fract_z.is_some();
    if !use_cartesian && !use_fractional {
        return Err(CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: "CIF _atom_site loop lacks complete Cartesian or fractional X/Y/Z columns"
                .to_string(),
        });
    }
    if use_fractional && cell.is_none() {
        return Err(CompatError::InvalidFormat {
            format: "CIF",
            line: 0,
            message: "CIF fractional coordinates require valid _cell_length_a/b/c parameters"
                .to_string(),
        });
    }

    let col_type_sym = atom_loop.col(&["_atom_site.type_symbol", "_atom_site_type_symbol"]);
    let col_label = atom_loop.col(&[
        "_atom_site.auth_atom_id",
        "_atom_site.label_atom_id",
        "_atom_site_label",
    ]);
    let col_comp = atom_loop.col(&[
        "_atom_site.auth_comp_id",
        "_atom_site.label_comp_id",
        "_atom_site_ chemical_conn_number",
    ]);
    let col_chain = atom_loop.col(&["_atom_site.auth_asym_id", "_atom_site.label_asym_id"]);
    let col_seq = atom_loop.col(&["_atom_site.auth_seq_id", "_atom_site.label_seq_id"]);
    let col_alt = atom_loop.col(&["_atom_site.label_alt_id"]);
    let col_model = atom_loop.col(&["_atom_site.pdbx_pdb_model_num"]);

    // 3. Optional crystallographic symmetry operations (only applied to fractional-coordinate crystal CIFs)
    let mut symops = Vec::new();
    if use_fractional {
        for lp in &loops {
            if let Some(sc) = lp.col(&[
                "_space_group_symop_operation_xyz",
                "_space_group_symop.operation_xyz",
                "_symmetry_equiv_pos_as_xyz",
                "_symmetry_equiv_pos.as_xyz",
            ]) {
                if lp.rows.len() > MAX_SYMOPS {
                    return Err(CompatError::SecurityLimitExceeded(format!(
                        "CIF symmetry operator count {} exceeds limit {MAX_SYMOPS}",
                        lp.rows.len()
                    )));
                }
                for row in &lp.rows {
                    symops.push(SymOp::parse(&row[sc])?);
                }
                break;
            }
        }
        if symops.is_empty() {
            symops.push(SymOp::identity());
        }
    }

    let title = get_scalar_or_loop(&[
        "_struct.title",
        "_chemical_name_common",
        "_chemical_name_systematic",
        "_chemical_formula_sum",
    ])
    .unwrap_or_else(|| block_name.clone());

    let mut mol = Molecule {
        name: title,
        cell,
        source_sha256: Some(file_sha),
        ..Default::default()
    };

    let mut atom_buf = AtomBuffer::new(atom_loop.rows.len().min(65_536));
    // Map `(chain_id, res_seq, atom_name)` -> `AtomId` for optional `_struct_conn` covalent bond wiring
    let mut site_lookup: HashMap<(String, i32, String), u32> = HashMap::new();
    let mut first_model_id: Option<String> = None;
    let mut placed_fract_by_elem: Vec<(ElementIndex, [f64; 3])> = Vec::new();
    let dedup_sq = SPECIAL_POS_DEDUP_TOL_ANG * SPECIAL_POS_DEDUP_TOL_ANG;

    for (row_idx, row) in atom_loop.rows.iter().enumerate() {
        // Filter multi-model NMR mmCIF to the first model cleanly
        if let Some(mc) = col_model {
            let mval = row[mc].trim();
            if !mval.is_empty() && mval != "?" && mval != "." {
                match &first_model_id {
                    None => first_model_id = Some(mval.to_string()),
                    Some(first) if first != mval => continue,
                    _ => {}
                }
            }
        }
        // Keep primary alternate conformation (`A`, `.`, `?`, empty) to avoid overlapping altlocs
        if let Some(ac) = col_alt {
            let aval = row[ac].trim();
            if !aval.is_empty() && aval != "." && aval != "?" && aval != "A" && aval != "1" {
                continue;
            }
        }

        let raw_type = col_type_sym.map(|c| row[c].as_str());
        let raw_label = col_label.map(|c| row[c].as_str());
        let elem = resolve_element_symbol(raw_type, raw_label).ok_or_else(|| {
            CompatError::InvalidFormat {
                format: "CIF",
                line: row_idx + 1,
                message: format!(
                    "unrecognized element symbol (type={:?}, label={:?})",
                    raw_type, raw_label
                ),
            }
        })?;

        let atom_name_str = raw_label
            .filter(|s| !s.is_empty() && *s != "?" && *s != ".")
            .unwrap_or(elem.element().symbol);
        let comp_str = col_comp
            .map(|c| row[c].trim())
            .filter(|s| !s.is_empty() && *s != "?" && *s != ".")
            .unwrap_or(if use_fractional { "CRY" } else { "MOL" });
        let chain_str = col_chain
            .map(|c| row[c].trim())
            .filter(|s| !s.is_empty() && *s != "?" && *s != ".")
            .unwrap_or("A");
        let res_seq = col_seq
            .and_then(|c| row[c].trim().parse::<i32>().ok())
            .unwrap_or(1);

        let chain_idx = mol.chains.intern(chain_str);
        let res_idx = mol.residues.intern(chain_idx, res_seq, ' ', comp_str);
        let name_idx = mol.atom_names.intern(atom_name_str);

        if use_cartesian {
            let cx = col_cart_x.unwrap_or(0);
            let cy = col_cart_y.unwrap_or(0);
            let cz = col_cart_z.unwrap_or(0);
            let x = parse_cif_f64(&row[cx], "_atom_site.Cartn_x")?;
            let y = parse_cif_f64(&row[cy], "_atom_site.Cartn_y")?;
            let z = parse_cif_f64(&row[cz], "_atom_site.Cartn_z")?;
            let aid = atom_buf.elements.len() as u32;
            atom_buf.positions.extend_from_slice(&[x, y, z]);
            atom_buf.elements.push(elem);
            atom_buf.name_indices.push(name_idx);
            atom_buf.residue_indices.push(res_idx);
            atom_buf.chain_indices.push(chain_idx);
            site_lookup.insert(
                (chain_str.to_string(), res_seq, atom_name_str.to_string()),
                aid,
            );
        } else if let Some(ref uc) = cell {
            let fx_col = col_fract_x.unwrap_or(0);
            let fy_col = col_fract_y.unwrap_or(0);
            let fz_col = col_fract_z.unwrap_or(0);
            let fx = parse_cif_f64(&row[fx_col], "_atom_site_fract_x")?;
            let fy = parse_cif_f64(&row[fy_col], "_atom_site_fract_y")?;
            let fz = parse_cif_f64(&row[fz_col], "_atom_site_fract_z")?;
            for op in &symops {
                let f_sym = op.apply_wrapped([fx, fy, fz]);
                let is_dup = placed_fract_by_elem
                    .iter()
                    .any(|&(e_prev, f_prev)| e_prev == elem && min_image_dist_sq(uc, f_sym, f_prev) < dedup_sq);
                if is_dup {
                    continue;
                }
                if atom_buf.elements.len() >= MAX_CIF_ATOMS {
                    return Err(CompatError::SecurityLimitExceeded(format!(
                        "symmetry-expanded CIF exceeds {MAX_CIF_ATOMS} atoms"
                    )));
                }
                placed_fract_by_elem.push((elem, f_sym));
                let cart = fract_to_cart(uc, f_sym);
                atom_buf.positions.extend_from_slice(&cart);
                atom_buf.elements.push(elem);
                atom_buf.name_indices.push(name_idx);
                atom_buf.residue_indices.push(res_idx);
                atom_buf.chain_indices.push(chain_idx);
            }
        }
    }

    if atom_buf.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let words = atom_buf.len().div_ceil(64);
    atom_buf.selected = vec![0u64; words];
    atom_buf.hidden = vec![0u64; words];
    mol.atoms = atom_buf;

    // 4. Parse optional `_struct_conn` covalent cross-links (disulfide / ligand covalent bonds)
    let mut bonds = BondBuffer::default();
    for lp in &loops {
        if let (
            Some(c_type),
            Some(c_ch1),
            Some(c_seq1),
            Some(c_at1),
            Some(c_ch2),
            Some(c_seq2),
            Some(c_at2),
        ) = (
            lp.col(&["_struct_conn.conn_type_id"]),
            lp.col(&["_struct_conn.ptnr1_auth_asym_id", "_struct_conn.ptnr1_label_asym_id"]),
            lp.col(&["_struct_conn.ptnr1_auth_seq_id", "_struct_conn.ptnr1_label_seq_id"]),
            lp.col(&["_struct_conn.ptnr1_label_atom_id", "_struct_conn.ptnr1_auth_atom_id"]),
            lp.col(&["_struct_conn.ptnr2_auth_asym_id", "_struct_conn.ptnr2_label_asym_id"]),
            lp.col(&["_struct_conn.ptnr2_auth_seq_id", "_struct_conn.ptnr2_label_seq_id"]),
            lp.col(&["_struct_conn.ptnr2_label_atom_id", "_struct_conn.ptnr2_auth_atom_id"]),
        ) {
            for r in &lp.rows {
                let kind = r[c_type].to_ascii_lowercase();
                if !kind.starts_with("covale") && !kind.starts_with("disulf") {
                    continue;
                }
                let Ok(s1) = r[c_seq1].trim().parse::<i32>() else {
                    continue;
                };
                let Ok(s2) = r[c_seq2].trim().parse::<i32>() else {
                    continue;
                };
                let k1 = (r[c_ch1].trim().to_string(), s1, r[c_at1].trim().to_string());
                let k2 = (r[c_ch2].trim().to_string(), s2, r[c_at2].trim().to_string());
                if let (Some(&a1), Some(&a2)) = (site_lookup.get(&k1), site_lookup.get(&k2))
                    && a1 != a2
                {
                    bonds.atom_a.push(AtomId(a1.min(a2)));
                    bonds.atom_b.push(AtomId(a1.max(a2)));
                    bonds.order.push(BondOrder::Single);
                    bonds.origin.push(BondOrigin::SourceUnambiguous);
                }
            }
        }
    }
    mol.bonds = bonds;

    Ok(mol)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_crystallographic_cif_with_symops_and_uncertainties() {
        // NaCl rock-salt reduced 2-site test with 4 face-centering translations -> 8 atoms in conventional cell
        let cif = r#"
data_NaCl_crystal
_chemical_name_common 'Sodium Chloride'
_cell_length_a    5.6402(3)
_cell_length_b    5.6402(3)
_cell_length_c    5.6402(3)
_cell_angle_alpha 90
_cell_angle_beta  90
_cell_angle_gamma 90

loop_
_symmetry_equiv_pos_as_xyz
'x, y, z'
'x, y+1/2, z+1/2'
'x+1/2, y, z+1/2'
'x+1/2, y+1/2, z'

loop_
_atom_site_label
_atom_site_type_symbol
_atom_site_fract_x
_atom_site_fract_y
_atom_site_fract_z
Na1 Na1+ 0.0000(0) 0.0000(0) 0.0000(0)
Cl1 Cl1- 0.5000(0) 0.5000(0) 0.5000(0)
"#;
        assert!(looks_like_cif(cif));
        let mol = parse_cif(cif).expect("parse NaCl CIF");
        assert_eq!(mol.name, "Sodium Chloride");
        assert_eq!(mol.atoms.len(), 8, "4 F-centering ops x 2 basis sites = 8 atoms");
        let cell = mol.cell.expect("unit cell");
        assert!((cell.a - 5.6402).abs() < 1e-4);
    }

    #[test]
    fn parses_biomolecular_mmcif_first_model_and_disulfide_conn() {
        let mmcif = r#"
data_1TST
_struct.title 'Mini Peptide mmCIF'
_cell.length_a 25.0
_cell.length_b 25.0
_cell.length_c 25.0
_cell.angle_alpha 90.0
_cell.angle_beta  90.0
_cell.angle_gamma 90.0

loop_
_atom_site.group_PDB
_atom_site.id
_atom_site.type_symbol
_atom_site.label_atom_id
_atom_site.label_alt_id
_atom_site.label_comp_id
_atom_site.label_asym_id
_atom_site.label_seq_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.pdbx_PDB_model_num
ATOM 1 N  N  . CYS AA 1 0.000 0.000 0.000 1
ATOM 2 C  CA . CYS AA 1 1.458 0.000 0.000 1
ATOM 3 S  SG . CYS AA 1 2.100 1.650 0.000 1
ATOM 4 S  SG . CYS AA 2 2.100 3.680 0.000 1
ATOM 5 S  SG B CYS AA 2 2.250 3.680 0.000 1
ATOM 6 N  N  . CYS AA 1 9.000 9.000 9.000 2

loop_
_struct_conn.id
_struct_conn.conn_type_id
_struct_conn.ptnr1_label_asym_id
_struct_conn.ptnr1_label_seq_id
_struct_conn.ptnr1_label_atom_id
_struct_conn.ptnr2_label_asym_id
_struct_conn.ptnr2_label_seq_id
_struct_conn.ptnr2_label_atom_id
disulf1 disulf AA 1 SG AA 2 SG
"#;
        let mol = parse_cif(mmcif).expect("parse mmCIF");
        // Model 2 (atom 6) and altloc B (atom 5) are excluded cleanly -> 4 atoms
        assert_eq!(mol.atoms.len(), 4);
        assert_eq!(mol.bonds.len(), 1);
        assert_eq!(mol.chains.get(mol.atoms.chain_indices[0]), Some("AA"));
    }

    #[test]
    fn rejects_non_finite_or_missing_cell_fractional_cif() {
        let bad = "data_bad\nloop_\n_atom_site_type_symbol\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\nC 0.1 0.2 0.3\n";
        assert!(parse_cif(bad).is_err());
    }
}
