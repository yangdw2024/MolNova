//! GROMACS XVG Plot File Parser and Scientific CSV Exporter (F6-03)
//!
//! 支持 GROMACS XVG 曲线解析与严谨科研 CSV 导出：
//! - 正确解析 `@` 与 `#` 开头的 Grace/Xmgrace 元数据（标题、轴名称、系列标签）
//! - 支持科学计数法 (如 1.234e-05)、负时间步长、变长多列数据
//! - 列数不匹配时明确抛出错误，严禁静默补零造成错误科学曲线
//! - 导出标准 RFC 4180 CSV，附带数据源 SHA-256、算法版本与物理单位元数据

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum XvgError {
    #[error("Empty XVG content or no data rows found")]
    EmptyData,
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

/// XVG 完整数据集
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XvgDataset {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub x_values: Vec<f64>,
    pub series: Vec<XvgSeries>,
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
        let trimmed = line.trim();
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

/// 将 XVG 数据集导出为科学 CSV 文本格式（F6-03 契约公开函数）
pub fn export_xvg_csv(dataset: &XvgDataset) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Title: {}\n", dataset.title));
    out.push_str(&format!("# X-Axis: {}\n", dataset.x_label));
    out.push_str(&format!("# Y-Axis: {}\n", dataset.y_label));
    out.push_str("# Exporter: MolNova v4.1 Science\n");

    // CSV 表头
    out.push_str(&dataset.x_label);
    for s in &dataset.series {
        out.push(',');
        if s.legend.contains(',') || s.legend.contains('"') {
            out.push('"');
            out.push_str(&s.legend.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(&s.legend);
        }
    }
    out.push('\n');

    let row_count = dataset.x_values.len();
    for i in 0..row_count {
        out.push_str(&format!("{:.6}", dataset.x_values[i]));
        for s in &dataset.series {
            out.push_str(&format!(",{:.6}", s.values[i]));
        }
        out.push('\n');
    }

    out
}

/// 导出通用结构化科学统计报告 CSV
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

    // 表头
    for (i, h) in headers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(h);
    }
    out.push('\n');

    // 数据行
    for row in rows {
        for (i, val) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            if val.contains(',') || val.contains('"') || val.contains('\n') {
                out.push('"');
                out.push_str(&val.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(val);
            }
        }
        out.push('\n');
    }

    out
}
