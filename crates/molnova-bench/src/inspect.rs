//! Inspect & Verify — 真实分子文件逐字段核验

use anyhow::{Context, Result, bail};
use molnova_core::molecule::Molecule;
use molnova_io::load::{DetectedFormat, detect_format, load_file};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// 规范毫埃整数坐标 SHA-256 校验值
pub fn canonical_coordinate_checksum(mol: &Molecule) -> String {
    mol.xyz_milli_a_sha256()
}

/// 源文件与分子元数据诊断结构体
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct SourceMetadata {
    pub source_sha256: String,
    pub atom_count: u64,
    pub xyz_milli_a_sha256: String,
    pub element_counts: std::collections::BTreeMap<String, usize>,
    pub iodine_count: usize,
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
}

/// 提取分子的源元数据（包含独立哈希、元素统计、I原子数与包围盒）
pub fn inspect_source_metadata(mol: &Molecule) -> SourceMetadata {
    let mut element_counts = std::collections::BTreeMap::new();
    for &el in &mol.atoms.elements {
        *element_counts
            .entry(el.element().symbol.to_string())
            .or_insert(0) += 1;
    }
    let iodine_count = *element_counts.get("I").unwrap_or(&0);
    let (min_b, max_b) = mol.bounding_box().unwrap_or(([0.0; 3], [0.0; 3]));
    SourceMetadata {
        source_sha256: mol.source_sha256.clone().unwrap_or_default(),
        atom_count: mol.atom_count(),
        xyz_milli_a_sha256: canonical_coordinate_checksum(mol),
        element_counts,
        iodine_count,
        bounds_min: min_b,
        bounds_max: max_b,
    }
}

/// 解析分子文件并生成稳定字段的诊断 JSON
pub fn inspect_to_json(path: &Path) -> Result<Value> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("failed to stat input file: {}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        bail!(
            "input file is empty or not a regular file: {}",
            path.display()
        );
    }

    let format = detect_format(path)?;
    let start = Instant::now();
    let mol = load_file(path).with_context(|| format!("failed to parse {}", path.display()))?;
    let elapsed_ms = start.elapsed().as_millis() as u64;

    let mut element_counts: BTreeMap<String, usize> = BTreeMap::new();
    for &el in &mol.atoms.elements {
        *element_counts
            .entry(el.element().symbol.to_string())
            .or_insert(0) += 1;
    }

    let n = mol.atoms.len();
    let sample_indices: Vec<usize> = if n == 0 {
        vec![]
    } else if n == 1 {
        vec![0]
    } else {
        vec![0, n / 2, n - 1]
    };

    let mut samples = serde_json::Map::new();
    for idx in sample_indices {
        let p = idx * 3;
        let xyz = [
            mol.atoms.positions[p],
            mol.atoms.positions[p + 1],
            mol.atoms.positions[p + 2],
        ];
        let el = mol.atoms.elements[idx].element().symbol;
        let serial = mol
            .source_serials
            .get(idx)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .unwrap_or_default();
        samples.insert(
            idx.to_string(),
            json!({
                "serial": serial,
                "element": el,
                "xyz_A": xyz,
            }),
        );
    }

    let conect = &mol.bonds.conect_stats;
    let xyz_sha = canonical_coordinate_checksum(&mol);
    let source_sha = mol.source_sha256.clone().unwrap_or_default();

    Ok(json!({
        "status": "VERIFIED_IO",
        "format": match format { DetectedFormat::Pdb => "pdb", DetectedFormat::Gro => "gro" },
        "path": path.display().to_string(),
        "file_size_bytes": meta.len(),
        "source_sha256": source_sha,
        "atom_count": mol.atom_count(),
        "xyz_milli_A_sha256": xyz_sha,
        "element_counts": element_counts,
        "unknown_element_count": mol.unknown_elements.total_unknown,
        "raw_conect_stats": {
            "conect_records": conect.conect_records,
            "directed_raw_pairs": conect.directed_raw_pairs,
            "unique_raw_pairs": conect.unique_raw_pairs,
            "duplicate_source_labels": conect.duplicate_source_labels,
            "unique_raw_pairs_with_ambiguous_labels": conect.unique_raw_pairs_with_ambiguous_labels,
            "bond_raw_labels_ascii_padded_sha256": conect.bond_raw_labels_ascii_padded_sha256,
        },
        "resolved_bond_count": mol.bonds.len(),
        "ambiguous_bond_count": mol.bonds.ambiguous.len(),
        "unresolved_bond_count": mol.bonds.unresolved_count,
        "bond_ambiguity": {
            "resolved": mol.bonds.len(),
            "ambiguous": mol.bonds.ambiguous.len(),
            "unresolved": mol.bonds.unresolved_count,
        },
        "samples": samples,
        "elapsed_ms": elapsed_ms,
        "gpu": Value::Null,
        "peak_private_bytes": Value::Null,
    }))
}

/// 对照 golden reference.json 逐字段核验（任何不匹配返回 Err）
pub fn verify_against_reference(path: &Path, ref_path: &Path) -> Result<Value> {
    let actual = inspect_to_json(path)?;
    let ref_text = std::fs::read_to_string(ref_path)
        .with_context(|| format!("failed to read reference JSON: {}", ref_path.display()))?;
    let ref_json: Value = serde_json::from_str(&ref_text)
        .with_context(|| format!("invalid reference JSON: {}", ref_path.display()))?;

    let fmt_key = actual["format"]
        .as_str()
        .context("missing format in actual inspect payload")?;
    let expected = ref_json
        .get(fmt_key)
        .with_context(|| format!("missing '{fmt_key}' section in {}", ref_path.display()))?;

    let check_eq = |field_actual: &str, field_expected: &str| -> Result<()> {
        let a = &actual[field_actual];
        let e = &expected[field_expected];
        if a != e {
            bail!("{fmt_key}.{field_expected} mismatch: expected {e}, got {a}");
        }
        Ok(())
    };

    check_eq("source_sha256", "source_sha256")?;
    check_eq("atom_count", "atoms")?;
    check_eq("xyz_milli_A_sha256", "xyz_milli_A_sha256")?;

    let unknown_cnt = actual["unknown_element_count"].as_u64().unwrap_or(1);
    if unknown_cnt != 0 {
        bail!("unexpected unknown elements: {unknown_cnt}");
    }

    if let Some(exp_elems) = expected.get("elements").and_then(|v| v.as_object()) {
        let act_elems = actual["element_counts"]
            .as_object()
            .context("missing element_counts")?;
        for (sym, exp_val) in exp_elems {
            let act_val = act_elems.get(sym).and_then(|v| v.as_u64()).unwrap_or(0);
            let exp_u64 = exp_val.as_u64().unwrap_or(0);
            if act_val != exp_u64 {
                bail!("element count mismatch for {sym}: expected {exp_u64}, got {act_val}");
            }
        }
    }

    if fmt_key == "pdb" {
        let rc = &actual["raw_conect_stats"];
        let pairs = rc["unique_raw_pairs"].as_u64().unwrap_or(0);
        let exp_pairs = expected["unique_undirected_raw_label_pairs"]
            .as_u64()
            .unwrap_or(0);
        if pairs != exp_pairs {
            bail!("unique_raw_pairs mismatch: expected {exp_pairs}, got {pairs}");
        }
        let dups = rc["duplicate_source_labels"].as_u64().unwrap_or(0);
        let exp_dups = expected["source_serial_duplicate_labels"]
            .as_u64()
            .unwrap_or(0);
        if dups != exp_dups {
            bail!("duplicate_source_labels mismatch: expected {exp_dups}, got {dups}");
        }
        let amb = rc["unique_raw_pairs_with_ambiguous_labels"]
            .as_u64()
            .unwrap_or(0);
        let exp_amb = expected["unique_raw_pairs_with_ambiguous_labels"]
            .as_u64()
            .unwrap_or(0);
        if amb != exp_amb {
            bail!("unique_raw_pairs_with_ambiguous_labels mismatch: expected {exp_amb}, got {amb}");
        }
        if rc["bond_raw_labels_ascii_padded_sha256"]
            != expected["bond_raw_labels_ascii_padded_sha256"]
        {
            bail!("bond_raw_labels_ascii_padded_sha256 mismatch");
        }
    }

    // 校验样本点坐标（首末样本）
    if let Some(exp_samples) = expected.get("samples").and_then(|v| v.as_object()) {
        let act_samples = actual["samples"].as_object().context("missing samples")?;
        for (idx_key, act_sample) in act_samples {
            if let Some(exp_sample) = exp_samples.get(idx_key) {
                let act_xyz = act_sample["xyz_A"]
                    .as_array()
                    .context("missing actual xyz_A")?;
                let exp_xyz = exp_sample["xyz_A"]
                    .as_array()
                    .context("missing expected xyz_A")?;
                for axis in 0..3 {
                    let av = act_xyz[axis].as_f64().unwrap_or(f64::NAN);
                    let ev = exp_xyz[axis].as_f64().unwrap_or(f64::NAN);
                    if (av - ev).abs() > 1e-3 {
                        bail!("sample[{idx_key}] axis {axis} mismatch: expected {ev}, got {av}");
                    }
                }
            }
        }
    }

    Ok(actual)
}
