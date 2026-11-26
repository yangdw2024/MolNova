//! GROMACS XVG Plot File Parser and Scientific CSV Exporter (F6-03 / P5-13)
//!
//! 支持 GROMACS XVG 曲线解析与严谨科研 CSV 导出：
//! - 正确跳过 `@` 与 `#` 开头的 Grace/Xmgrace 元数据，同时完整保留标题、时间轴/纵轴标签与多系列图例
//! - 支持空行、科学计数法 (如 -1.234e-05 / 3.45E+02)、负时间步长、多列 series
//! - 列数不匹配或含 NaN/Inf 时明确抛出错误，严禁静默补零造成错误科学曲线
//! - `parse_xvg_file(path)` 自动计算源文件 SHA-256 (`source_hash`)
//! - `report_csv` / `export_xvg_csv_selected` 导出 Excel 兼容 RFC 4180 CSV（可选 UTF-8 BOM），
//!   显式记录物理单位、参数、统计方法、样本量与 `source_hash`

use molnova_core::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum XvgError {
    #[error("I/O error reading XVG file: {0}")]
    IoError(String),
    #[error("Empty XVG content or no data rows found")]
    EmptyData,
    #[error(
        "Invalid column count at line {line}: expected at least 2 columns (x + >=1 series), found {found}"
    )]
    InvalidColumnCount { line: usize, found: usize },
    #[error("Inconsistent column count at line {line}: expected {expected}, found {found}")]
    InconsistentColumns {
        line: usize,
        expected: usize,
        found: usize,
    },
    #[error("Failed to parse number at line {line}, token '{token}': {message}")]
    NumberParseError {
        line: usize,
        token: String,
        message: String,
    },
}

/// XVG 单条数据系列
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XvgSeries {
    pub legend: String,
    pub values: Vec<f64>,
}

/// 单条数据系列的描述性统计摘要（样本量、均值、无偏标准差 ddof=1、极值）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XvgSeriesStats {
    pub legend: String,
    pub sample_count: usize,
    pub mean: f64,
    pub std_dev: f64,
    pub min: f64,
    pub max: f64,
    pub statistical_method: String,
}

/// XVG 完整数据集
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XvgDataset {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub x_values: Vec<f64>,
    pub series: Vec<XvgSeries>,
    #[serde(default)]
    pub source_hash: Option<String>,
}

impl XvgDataset {
    /// 样本点总数
    pub fn sample_count(&self) -> usize {
        self.x_values.len()
    }

    /// 对每条 series 计算样本量、均值与无偏样本标准差 (ddof = 1)
    pub fn series_stats(&self) -> Vec<XvgSeriesStats> {
        self.series
            .iter()
            .map(|s| {
                let n = s.values.len();
                if n == 0 {
                    return XvgSeriesStats {
                        legend: s.legend.clone(),
                        sample_count: 0,
                        mean: 0.0,
                        std_dev: 0.0,
                        min: 0.0,
                        max: 0.0,
                        statistical_method: "sample_mean_and_unbiased_stddev_ddof1".to_string(),
                    };
                }
                // Welford 在线算法避免大数相消
                let mut mean = 0.0f64;
                let mut m2 = 0.0f64;
                let mut min_v = f64::INFINITY;
                let mut max_v = f64::NEG_INFINITY;
                for (i, &v) in s.values.iter().enumerate() {
                    let k = (i + 1) as f64;
                    let delta = v - mean;
                    mean += delta / k;
                    let delta2 = v - mean;
                    m2 += delta * delta2;
                    if v < min_v {
                        min_v = v;
                    }
                    if v > max_v {
                        max_v = v;
                    }
                }
                let std_dev = if n > 1 {
                    (m2 / ((n - 1) as f64)).sqrt()
                } else {
                    0.0
                };
                XvgSeriesStats {
                    legend: s.legend.clone(),
                    sample_count: n,
                    mean,
                    std_dev,
                    min: min_v,
                    max: max_v,
                    statistical_method: "sample_mean_and_unbiased_stddev_ddof1".to_string(),
                }
            })
            .collect()
    }
}

/// 从磁盘路径流式读取并解析 GROMACS XVG 文件，自动附加源文件 SHA-256 (`source_hash`)
pub fn parse_xvg_file(path: &Path) -> Result<XvgDataset, XvgError> {
    let bytes = std::fs::read(path)
        .map_err(|e| XvgError::IoError(format!("Failed to read '{}': {}", path.display(), e)))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let sha = hasher.finalize_hex();

    let content = String::from_utf8(bytes)
        .map_err(|e| XvgError::IoError(format!("Non-UTF-8 XVG '{}': {}", path.display(), e)))?;
    let mut ds = parse_xvg(&content)?;
    ds.source_hash = Some(sha);
    Ok(ds)
}

/// 解析 GROMACS XVG 文本格式
pub fn parse_xvg(content: &str) -> Result<XvgDataset, XvgError> {
    let mut title = "GROMACS XVG Plot".to_string();
    let mut x_label = "Time (ps)".to_string();
    let mut y_label = "Value".to_string();
    let mut legends: Vec<String> = Vec::new();

    let mut x_values = Vec::new();
    let mut raw_rows: Vec<Vec<f64>> = Vec::new();
    let mut expected_cols = None;

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() {
            continue;
        }

        // 解析 Grace 注释与元数据
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('@') {
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("title")
                && let Some(t) = extract_quoted_text(trimmed)
            {
                title = t;
            } else if lower.contains("xaxis")
                && lower.contains("label")
                && let Some(l) = extract_quoted_text(trimmed)
            {
                x_label = l;
            } else if lower.contains("yaxis")
                && lower.contains("label")
                && let Some(l) = extract_quoted_text(trimmed)
            {
                y_label = l;
            } else if lower.contains("legend")
                && let Some(leg) = extract_quoted_text(trimmed)
            {
                legends.push(leg);
            }
            continue;
        }

        // 解析数值行
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        if tokens.len() < 2 {
            return Err(XvgError::InvalidColumnCount {
                line: line_idx + 1,
                found: tokens.len(),
            });
        }

        if let Some(exp) = expected_cols {
            if tokens.len() != exp {
                return Err(XvgError::InconsistentColumns {
                    line: line_idx + 1,
                    expected: exp,
                    found: tokens.len(),
                });
            }
        } else {
            expected_cols = Some(tokens.len());
        }

        let mut row_vals = Vec::with_capacity(tokens.len() - 1);
        for (col_idx, &tok) in tokens.iter().enumerate() {
            let val = tok.parse::<f64>().map_err(|e| XvgError::NumberParseError {
                line: line_idx + 1,
                token: tok.to_string(),
                message: e.to_string(),
            })?;
            if !val.is_finite() {
                return Err(XvgError::NumberParseError {
                    line: line_idx + 1,
                    token: tok.to_string(),
                    message: "non-finite float (NaN/Inf) rejected".to_string(),
                });
            }

            if col_idx == 0 {
                x_values.push(val);
            } else {
                row_vals.push(val);
            }
        }
        raw_rows.push(row_vals);
    }

    if x_values.is_empty() {
        return Err(XvgError::EmptyData);
    }

    let num_series = raw_rows[0].len();
    let mut series_vec = Vec::with_capacity(num_series);

    for s_idx in 0..num_series {
        let leg = legends
            .get(s_idx)
            .cloned()
            .unwrap_or_else(|| format!("Series_{}", s_idx + 1));
        let mut s_vals = Vec::with_capacity(raw_rows.len());
        for row in &raw_rows {
            s_vals.push(row[s_idx]);
        }
        series_vec.push(XvgSeries {
            legend: leg,
            values: s_vals,
        });
    }

    Ok(XvgDataset {
        title,
        x_label,
        y_label,
        x_values,
        series: series_vec,
        source_hash: None,
    })
}

fn extract_quoted_text(line: &str) -> Option<String> {
    let first = line.find('"')?;
    let last = line.rfind('"')?;
    if first < last {
        Some(line[first + 1..last].to_string())
    } else {
        None
    }
}

fn write_csv_cell(out: &mut String, val: &str) {
    if val.contains(',') || val.contains('"') || val.contains('\n') || val.contains('\r') {
        out.push('"');
        out.push_str(&val.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(val);
    }
}

/// 将 XVG 数据集导出为科学 CSV 文本格式（F6-03 兼容契约公开函数）
pub fn export_xvg_csv(dataset: &XvgDataset) -> String {
    let all: Vec<usize> = (0..dataset.series.len()).collect();
    export_xvg_csv_selected(dataset, &all, false)
}

/// 导出同图多 series 中用户选定的曲线为 Excel 兼容科学 CSV（含单位、样本量、统计方法与 source_hash）
pub fn export_xvg_csv_selected(
    dataset: &XvgDataset,
    selected_indices: &[usize],
    excel_utf8_bom: bool,
) -> String {
    let mut out = String::new();
    if excel_utf8_bom {
        out.push('\u{feff}');
    }
    let src_hash = dataset.source_hash.as_deref().unwrap_or("unhashed");
    out.push_str(&format!("# Title: {}\n", dataset.title));
    out.push_str(&format!("# X-Axis: {}\n", dataset.x_label));
    out.push_str(&format!("# Y-Axis: {}\n", dataset.y_label));
    out.push_str(&format!(
        "# Units: X={}, Y={}\n",
        dataset.x_label, dataset.y_label
    ));
    out.push_str(&format!("# SampleCount: {}\n", dataset.x_values.len()));
    out.push_str("# StatisticalMethod: sample_mean_and_unbiased_stddev_ddof1\n");
    out.push_str(&format!("# SourceHash: {}\n", src_hash));
    out.push_str("# Exporter: MolNova v4.1 Science\n");

    let valid_indices: Vec<usize> = selected_indices
        .iter()
        .copied()
        .filter(|&i| i < dataset.series.len())
        .collect();

    // CSV 表头
    write_csv_cell(&mut out, &dataset.x_label);
    for &idx in &valid_indices {
        out.push(',');
        write_csv_cell(&mut out, &dataset.series[idx].legend);
    }
    out.push('\n');

    let row_count = dataset.x_values.len();
    for i in 0..row_count {
        out.push_str(&format!("{:.6}", dataset.x_values[i]));
        for &idx in &valid_indices {
            out.push_str(&format!(",{:.6}", dataset.series[idx].values[i]));
        }
        out.push('\n');
    }

    out
}

/// P5-13 契约：`report_csv` 带物理单位、分析参数、统计方法、样本量、数据源哈希与可选 Excel UTF-8 BOM
#[allow(clippy::too_many_arguments)]
pub fn report_csv(
    title: &str,
    units: &str,
    parameters: &[(&str, &str)],
    source_hash: &str,
    statistical_method: &str,
    sample_count: usize,
    headers: &[&str],
    rows: &[Vec<String>],
    excel_utf8_bom: bool,
) -> String {
    let mut out = String::new();
    if excel_utf8_bom {
        out.push('\u{feff}');
    }
    out.push_str(&format!("# Report: {}\n", title));
    out.push_str(&format!("# Units: {}\n", units));
    out.push_str(&format!("# StatisticalMethod: {}\n", statistical_method));
    out.push_str(&format!("# SampleCount: {}\n", sample_count));
    out.push_str(&format!("# SourceHash: {}\n", source_hash));
    for (k, v) in parameters {
        out.push_str(&format!("# Param.{}: {}\n", k, v));
    }
    out.push_str("# Generator: MolNova v4.1 Science\n");

    for (i, h) in headers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_csv_cell(&mut out, h);
    }
    out.push('\n');

    for row in rows {
        for (i, val) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_csv_cell(&mut out, val);
        }
        out.push('\n');
    }

    out
}

/// 导出通用结构化科学统计报告 CSV（F6-03 兼容契约）
pub fn export_report_csv(
    title: &str,
    metadata: &[(&str, &str)],
    headers: &[&str],
    rows: &[Vec<String>],
) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Report: {}\n", title));
    for (k, v) in metadata {
        out.push_str(&format!("# {}: {}\n", k, v));
    }
    out.push_str("# Generator: MolNova v4.1 Science\n");

    for (i, h) in headers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_csv_cell(&mut out, h);
    }
    out.push('\n');

    for row in rows {
        for (i, val) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_csv_cell(&mut out, val);
        }
        out.push('\n');
    }

    out
}
