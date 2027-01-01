//! Restricted Read-Only / Whitelisted JSON Macro Engine (P6-11)
//!
//! 严格受限的 JSON 命令白名单宏引擎（替代不可控的嵌入 Python / Shell 控制台）：
//! - 仅允许 4 类声明式操作：`load`, `select`, `view`, `export`（`#[serde(deny_unknown_fields)]`）
//! - 绝不执行任意 Python、系统命令、脚本或外部进程
//! - 内置步数上限、字节上限、运行超时上限与沙箱目录路径穿越拦截
//! - 对含副作用命令 (`load`, `export`) 要求显式 UI 确认，并输出带环境版本与哈希的可重放记录 ([`MacroTranscript`])

use crate::selection_dsl::{evaluate_selection_bitset, parse_selection_expr};
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::time::Instant;
use thiserror::Error;

pub const MACRO_SCHEMA_VERSION: &str = "molnova.macro.v1";
pub const MAX_ALLOWED_SCRIPT_BYTES: usize = 64 * 1024;
pub const MAX_ALLOWED_COMMANDS: usize = 256;
pub const MAX_ALLOWED_RUNTIME_MS: u64 = 30_000;

#[derive(Debug, Error)]
pub enum MacroError {
    #[error("Macro script size {size} bytes exceeds safety limit ({limit} bytes)")]
    ScriptTooLarge { size: usize, limit: usize },

    #[error(
        "Invalid macro JSON schema (only whitelisted ops load/select/view/export are permitted; no Python/shell execution): {0}"
    )]
    SchemaInvalid(String),

    #[error("Unsupported macro schema_version '{0}' (expected '{MACRO_SCHEMA_VERSION}')")]
    UnsupportedSchemaVersion(String),

    #[error("Macro command count {count} exceeds configured limit {limit}")]
    CommandLimitExceeded { count: usize, limit: usize },

    #[error("Macro execution timed out after {elapsed_ms} ms (limit {limit_ms} ms)")]
    TimeoutExceeded { elapsed_ms: u64, limit_ms: u64 },

    #[error("Sandbox path violation for '{raw_path}': {reason}")]
    SandboxViolation { raw_path: String, reason: String },

    #[error("UI confirmation required before executing side-effect commands: {}", commands.join(", "))]
    SideEffectConfirmationRequired { commands: Vec<String> },

    #[error("Macro step {step} failed: {message}")]
    ExecutionFailed { step: usize, message: String },
}

/// 宏资源限制配置（解码时强制夹紧至硬上限）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroLimits {
    #[serde(default = "default_max_commands")]
    pub max_commands: usize,
    #[serde(default = "default_max_runtime_ms")]
    pub max_runtime_ms: u64,
    #[serde(default = "default_max_memory_mb")]
    pub max_memory_mb: usize,
}

fn default_max_commands() -> usize {
    64
}
fn default_max_runtime_ms() -> u64 {
    5_000
}
fn default_max_memory_mb() -> usize {
    256
}

impl Default for MacroLimits {
    fn default() -> Self {
        Self {
            max_commands: default_max_commands(),
            max_runtime_ms: default_max_runtime_ms(),
            max_memory_mb: default_max_memory_mb(),
        }
    }
}

/// 受限 JSON 宏白名单指令（仅 `load` / `select` / `view` / `export`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum MacroCommand {
    /// 从沙箱内加载分子结构文件（含副作用：需 UI 确认）
    Load { path: String },
    /// 执行安全选择 DSL 查询（只读）
    Select { query: String },
    /// 调整相机与显示模式（只读）
    View {
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        representation: Option<String>,
        #[serde(default)]
        orbit_yaw_deg: Option<f32>,
        #[serde(default)]
        orbit_pitch_deg: Option<f32>,
        #[serde(default)]
        zoom_factor: Option<f32>,
    },
    /// 导出摘要/图像至沙箱内（含副作用：需 UI 确认）
    Export { kind: String, path: String },
}

impl MacroCommand {
    pub fn op_name(&self) -> &'static str {
        match self {
            Self::Load { .. } => "load",
            Self::Select { .. } => "select",
            Self::View { .. } => "view",
            Self::Export { .. } => "export",
        }
    }

    /// 是否属于副作用命令（需要 UI 明确提示并由用户确认）
    pub fn has_side_effect(&self) -> bool {
        matches!(self, Self::Load { .. } | Self::Export { .. })
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Load { path } => format!("load('{path}')"),
            Self::Select { query } => format!("select('{query}')"),
            Self::View {
                preset,
                representation,
                ..
            } => format!("view(preset={preset:?}, rep={representation:?})"),
            Self::Export { kind, path } => format!("export({kind} -> '{path}')"),
        }
    }
}

/// 顶层宏脚本结构
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroScript {
    pub schema_version: String,
    pub name: String,
    #[serde(default)]
    pub limits: MacroLimits,
    pub commands: Vec<MacroCommand>,
}

/// 宏执行策略（沙箱目录 + 副作用确认开关）
#[derive(Debug, Clone)]
pub struct MacroExecutionPolicy {
    pub sandbox_root: PathBuf,
    pub allow_side_effects_confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MacroStepLog {
    pub step: usize,
    pub op: String,
    pub summary: String,
    pub side_effect: bool,
    pub detail: String,
}

/// 可重放、确定性的宏执行记录（包含软件环境版本与脚本哈希）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MacroTranscript {
    pub molnova_version: String,
    pub schema_version: String,
    pub macro_name: String,
    pub script_sha256: String,
    pub executed_steps: Vec<MacroStepLog>,
    pub final_selected_count: usize,
    pub final_representation: String,
    pub final_preset: String,
    pub deterministic_state_hash: String,
}

/// 严格解码并校验 JSON 宏脚本（校验大小、schema 版本、白名单命令、DSL 语法与步数限制）
pub fn parse_macro_script(json_text: &str) -> Result<MacroScript, MacroError> {
    if json_text.len() > MAX_ALLOWED_SCRIPT_BYTES {
        return Err(MacroError::ScriptTooLarge {
            size: json_text.len(),
            limit: MAX_ALLOWED_SCRIPT_BYTES,
        });
    }

    let script: MacroScript =
        serde_json::from_str(json_text).map_err(|e| MacroError::SchemaInvalid(e.to_string()))?;

    if script.schema_version != MACRO_SCHEMA_VERSION {
        return Err(MacroError::UnsupportedSchemaVersion(
            script.schema_version.clone(),
        ));
    }

    let eff_max_cmds = script.limits.max_commands.min(MAX_ALLOWED_COMMANDS);
    if script.commands.len() > eff_max_cmds {
        return Err(MacroError::CommandLimitExceeded {
            count: script.commands.len(),
            limit: eff_max_cmds,
        });
    }

    // 预校验所有 Select 命令的 DSL 语法与 Export 的允许类型
    for (idx, cmd) in script.commands.iter().enumerate() {
        match cmd {
            MacroCommand::Select { query } => {
                parse_selection_expr(query).map_err(|e| MacroError::ExecutionFailed {
                    step: idx + 1,
                    message: format!("Invalid select DSL: {e}"),
                })?;
            }
            MacroCommand::Export { kind, .. } => {
                let k = kind.to_ascii_lowercase();
                if !matches!(k.as_str(), "summary_json" | "selection_csv" | "png") {
                    return Err(MacroError::SchemaInvalid(format!(
                        "Unsupported export kind '{kind}' (allowed: summary_json, selection_csv, png)"
                    )));
                }
            }
            _ => {}
        }
    }

    Ok(script)
}

/// 列出脚本中所有副作用命令（供 UI 展示确认提示）
pub fn pending_side_effect_summaries(script: &MacroScript) -> Vec<String> {
    script
        .commands
        .iter()
        .filter(|c| c.has_side_effect())
        .map(MacroCommand::summary)
        .collect()
}

/// 校验路径严格位于沙箱根目录下，阻止绝对路径、盘符、UNC 路径与 `..` 穿越
pub fn validate_sandbox_path(sandbox_root: &Path, raw_path: &str) -> Result<PathBuf, MacroError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(MacroError::SandboxViolation {
            raw_path: raw_path.to_string(),
            reason: "Path cannot be empty".to_string(),
        });
    }
    if trimmed.contains('\0') {
        return Err(MacroError::SandboxViolation {
            raw_path: raw_path.to_string(),
            reason: "NUL byte forbidden in path".to_string(),
        });
    }
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
        || trimmed.starts_with("~")
    {
        return Err(MacroError::SandboxViolation {
            raw_path: raw_path.to_string(),
            reason: "Absolute, drive-prefixed, UNC, or home paths are forbidden in macro sandbox"
                .to_string(),
        });
    }

    let slash_norm = trimmed.replace('\\', "/");
    let rel = Path::new(&slash_norm);
    let mut normalized = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MacroError::SandboxViolation {
                    raw_path: raw_path.to_string(),
                    reason: "Directory traversal ('..') or root/prefix components are forbidden"
                        .to_string(),
                });
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(MacroError::SandboxViolation {
            raw_path: raw_path.to_string(),
            reason: "Path resolves to sandbox root itself".to_string(),
        });
    }

    let joined = sandbox_root.join(&normalized);
    if let Ok(canon_root) = std::fs::canonicalize(sandbox_root)
        && let Ok(canon_target) = std::fs::canonicalize(&joined)
        && !canon_target.starts_with(&canon_root)
    {
        return Err(MacroError::SandboxViolation {
            raw_path: raw_path.to_string(),
            reason: "Canonical target escapes sandbox root (symlink traversal blocked)".to_string(),
        });
    }
    Ok(joined)
}

/// 执行白名单宏脚本，返回确定性可重放记录 ([`MacroTranscript`])
pub fn execute_macro_script(
    raw_json: &str,
    initial_molecule: Option<&Molecule>,
    policy: &MacroExecutionPolicy,
) -> Result<(MacroTranscript, Option<Molecule>, Vec<u32>), MacroError> {
    let script = parse_macro_script(raw_json)?;

    // 副作用门禁：未获 UI 显式确认时拒绝执行并列出所有副作用步骤
    let side_effects = pending_side_effect_summaries(&script);
    if !side_effects.is_empty() && !policy.allow_side_effects_confirmed {
        return Err(MacroError::SideEffectConfirmationRequired {
            commands: side_effects,
        });
    }

    let mut script_hasher = Sha256::new();
    script_hasher.update(raw_json.as_bytes());
    let script_sha256 = script_hasher.finalize_hex();

    let runtime_limit_ms = script.limits.max_runtime_ms.min(MAX_ALLOWED_RUNTIME_MS);
    let start = Instant::now();

    let mut active_mol: Option<Molecule> = initial_molecule.cloned();
    let mut selected_indices: Vec<u32> = Vec::new();
    let mut rep = "BallStick".to_string();
    let mut preset = "Default".to_string();
    let mut yaw = 0.0f32;
    let mut pitch = 0.0f32;
    let mut zoom = 1.0f32;
    let mut executed_steps = Vec::with_capacity(script.commands.len());

    for (idx, cmd) in script.commands.iter().enumerate() {
        let elapsed_ms = start.elapsed().as_millis() as u64;
        if elapsed_ms > runtime_limit_ms {
            return Err(MacroError::TimeoutExceeded {
                elapsed_ms,
                limit_ms: runtime_limit_ms,
            });
        }

        let detail = match cmd {
            MacroCommand::Load { path } => {
                let resolved = validate_sandbox_path(&policy.sandbox_root, path)?;
                let text = molnova_io::guard::read_text_file_bounded(
                    &resolved,
                    molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
                )
                .map_err(|e| MacroError::ExecutionFailed {
                    step: idx + 1,
                    message: format!("Failed to read '{}': {e}", resolved.display()),
                })?;
                let ext = resolved
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let loaded = match ext.as_str() {
                    "xyz" => crate::xyz::parse_xyz(&text),
                    "mol" | "sdf" => crate::mol_sdf::parse_mol(&text),
                    "mol2" => crate::mol2::parse_mol2(&text),
                    "pqr" => crate::pqr::parse_pqr(&text).map(|p| p.molecule),
                    "vasp" | "poscar" | "contcar" => {
                        crate::vasp::parse_vasp(&text).map(|v| v.molecule)
                    }
                    _ => Err(crate::error::CompatError::UnsupportedFormat(format!(
                        "Macro load supports xyz/mol/sdf/mol2/pqr/vasp in sandbox, got '.{ext}'"
                    ))),
                }
                .map_err(|e| MacroError::ExecutionFailed {
                    step: idx + 1,
                    message: format!("Failed to parse '{}': {e}", path),
                })?;
                let natoms = loaded.atoms.len();
                active_mol = Some(loaded);
                selected_indices.clear();
                format!("Loaded {natoms} atoms from '{path}'")
            }
            MacroCommand::Select { query } => {
                let mol = active_mol
                    .as_ref()
                    .ok_or_else(|| MacroError::ExecutionFailed {
                        step: idx + 1,
                        message: "No active molecule loaded before 'select'".to_string(),
                    })?;
                let ast = parse_selection_expr(query).map_err(|e| MacroError::ExecutionFailed {
                    step: idx + 1,
                    message: e.to_string(),
                })?;
                let bs = evaluate_selection_bitset(&ast, mol);
                selected_indices.clear();
                for atom_i in 0..bs.atom_count {
                    if bs.contains(atom_i) {
                        selected_indices.push(atom_i as u32);
                    }
                }
                format!(
                    "Selected {} / {} atoms",
                    selected_indices.len(),
                    mol.atoms.len()
                )
            }
            MacroCommand::View {
                preset: p,
                representation: r,
                orbit_yaw_deg,
                orbit_pitch_deg,
                zoom_factor,
            } => {
                if let Some(pv) = p {
                    preset = pv.clone();
                }
                if let Some(rv) = r {
                    rep = rv.clone();
                }
                if let Some(y) = orbit_yaw_deg {
                    yaw = *y;
                }
                if let Some(pt) = orbit_pitch_deg {
                    pitch = *pt;
                }
                if let Some(z) = zoom_factor {
                    zoom = (*z).clamp(0.05, 50.0);
                }
                format!(
                    "View updated: rep={rep}, preset={preset}, yaw={yaw:.1}, pitch={pitch:.1}, zoom={zoom:.2}"
                )
            }
            MacroCommand::Export { kind, path } => {
                let resolved = validate_sandbox_path(&policy.sandbox_root, path)?;
                if let Some(parent) = resolved.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| MacroError::ExecutionFailed {
                        step: idx + 1,
                        message: format!("Create export directory failed: {e}"),
                    })?;
                }
                let atom_count = active_mol.as_ref().map(|m| m.atoms.len()).unwrap_or(0);
                let payload = match kind.to_ascii_lowercase().as_str() {
                    "summary_json" => serde_json::to_string_pretty(&serde_json::json!({
                        "molnova_version": env!("CARGO_PKG_VERSION"),
                        "macro_name": script.name,
                        "script_sha256": script_sha256,
                        "atom_count": atom_count,
                        "selected_count": selected_indices.len(),
                        "representation": rep,
                        "preset": preset,
                    }))
                    .unwrap_or_else(|_| "{}".to_string()),
                    "selection_csv" => {
                        let mut csv = String::from("atom_index\n");
                        for &id in &selected_indices {
                            csv.push_str(&format!("{id}\n"));
                        }
                        csv
                    }
                    _ => format!(
                        "PNG export metadata: atoms={atom_count}, selected={}, rep={rep}\n",
                        selected_indices.len()
                    ),
                };
                std::fs::write(&resolved, payload).map_err(|e| MacroError::ExecutionFailed {
                    step: idx + 1,
                    message: format!("Write export '{path}' failed: {e}"),
                })?;
                format!("Exported {kind} to '{path}'")
            }
        };

        executed_steps.push(MacroStepLog {
            step: idx + 1,
            op: cmd.op_name().to_string(),
            summary: cmd.summary(),
            side_effect: cmd.has_side_effect(),
            detail,
        });
    }

    // 确定性状态哈希（保证相同输入得到完全一致的结果摘要）
    let mut state_hasher = Sha256::new();
    state_hasher.update(script_sha256.as_bytes());
    state_hasher.update(rep.as_bytes());
    state_hasher.update(preset.as_bytes());
    state_hasher.update(&yaw.to_bits().to_le_bytes());
    state_hasher.update(&pitch.to_bits().to_le_bytes());
    state_hasher.update(&zoom.to_bits().to_le_bytes());
    for &id in &selected_indices {
        state_hasher.update(&id.to_le_bytes());
    }
    let deterministic_state_hash = state_hasher.finalize_hex();

    let transcript = MacroTranscript {
        molnova_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: script.schema_version,
        macro_name: script.name,
        script_sha256,
        executed_steps,
        final_selected_count: selected_indices.len(),
        final_representation: rep,
        final_preset: preset,
        deterministic_state_hash,
    };

    Ok((transcript, active_mol, selected_indices))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_macro_script_validates_schema_size_limits_and_whitelist() {
        let huge = "a".repeat(MAX_ALLOWED_SCRIPT_BYTES + 1);
        assert!(matches!(
            parse_macro_script(&huge),
            Err(MacroError::ScriptTooLarge { .. })
        ));

        let bad_op = r#"{"schema_version":"molnova.macro.v1","name":"x","commands":[{"op":"exec","cmd":"ls"}]}"#;
        assert!(matches!(
            parse_macro_script(bad_op),
            Err(MacroError::SchemaInvalid(_))
        ));

        let bad_ver = r#"{"schema_version":"molnova.macro.v99","name":"x","commands":[]}"#;
        assert!(matches!(
            parse_macro_script(bad_ver),
            Err(MacroError::UnsupportedSchemaVersion(_))
        ));

        let too_many = r#"{"schema_version":"molnova.macro.v1","name":"x","limits":{"max_commands":1},"commands":[{"op":"view"},{"op":"view"}]}"#;
        assert!(matches!(
            parse_macro_script(too_many),
            Err(MacroError::CommandLimitExceeded { count: 2, limit: 1 })
        ));

        let bad_dsl = r#"{"schema_version":"molnova.macro.v1","name":"x","commands":[{"op":"select","query":"element Xx"}]}"#;
        assert!(matches!(
            parse_macro_script(bad_dsl),
            Err(MacroError::ExecutionFailed { step: 1, .. })
        ));

        let bad_export = r#"{"schema_version":"molnova.macro.v1","name":"x","commands":[{"op":"export","kind":"exe","path":"a.exe"}]}"#;
        assert!(matches!(
            parse_macro_script(bad_export),
            Err(MacroError::SchemaInvalid(_))
        ));

        let valid = r#"{"schema_version":"molnova.macro.v1","name":"ok","commands":[{"op":"load","path":"in.xyz"},{"op":"select","query":"element O"},{"op":"view","preset":"Hero","zoom_factor":1.5},{"op":"export","kind":"summary_json","path":"out/s.json"}]}"#;
        let script = parse_macro_script(valid).expect("valid script parses");
        assert_eq!(script.commands.len(), 4);
        assert_eq!(pending_side_effect_summaries(&script).len(), 2);
    }

    #[test]
    fn validate_sandbox_path_blocks_traversal_and_absolute_paths() {
        let root = std::env::temp_dir().join("molnova_macro_sandbox_check");
        for bad in [
            "",
            "   ",
            "a\0b.xyz",
            "/etc/passwd",
            "\\\\server\\share\\x",
            "C:\\Windows\\win.ini",
            "~/secret.xyz",
            "../escape.xyz",
            "sub/../../escape.xyz",
            ".",
        ] {
            assert!(
                matches!(validate_sandbox_path(&root, bad), Err(MacroError::SandboxViolation { .. })),
                "expected SandboxViolation for {bad:?}"
            );
        }

        let ok = validate_sandbox_path(&root, "nested/mol.xyz").expect("relative path accepted");
        assert!(ok.starts_with(&root));
        assert!(ok.ends_with(Path::new("nested").join("mol.xyz")));
    }

    #[test]
    fn execute_macro_script_enforces_side_effect_confirmation_gate() {
        let json = r#"{"schema_version":"molnova.macro.v1","name":"sidefx","commands":[{"op":"load","path":"a.xyz"},{"op":"export","kind":"png","path":"b.png"}]}"#;
        let policy = MacroExecutionPolicy {
            sandbox_root: std::env::temp_dir(),
            allow_side_effects_confirmed: false,
        };
        match execute_macro_script(json, None, &policy) {
            Err(MacroError::SideEffectConfirmationRequired { commands }) => {
                assert_eq!(commands.len(), 2);
                assert!(commands[0].contains("load('a.xyz')"));
                assert!(commands[1].contains("export(png -> 'b.png')"));
            }
            other => panic!("expected SideEffectConfirmationRequired, got {other:?}"),
        }
    }

    #[test]
    fn execute_macro_script_is_deterministic_and_handles_view_clamping() {
        let mol = crate::xyz::parse_xyz("2\nwater\nO 0.0 0.0 0.0\nH 0.96 0.0 0.0\n")
            .expect("xyz parses");
        let json = r#"{"schema_version":"molnova.macro.v1","name":"det","commands":[{"op":"select","query":"element O"},{"op":"view","preset":"Dark","representation":"VDW","zoom_factor":999.0}]}"#;
        let policy = MacroExecutionPolicy {
            sandbox_root: std::env::temp_dir(),
            allow_side_effects_confirmed: false,
        };

        let (t1, _, s1) = execute_macro_script(json, Some(&mol), &policy).expect("run 1");
        let (t2, _, s2) = execute_macro_script(json, Some(&mol), &policy).expect("run 2");
        assert_eq!(s1, vec![0]);
        assert_eq!(s1, s2);
        assert_eq!(t1.script_sha256, t2.script_sha256);
        assert_eq!(t1.deterministic_state_hash, t2.deterministic_state_hash);
        assert_eq!(t1.final_selected_count, 1);
        assert_eq!(t1.final_preset, "Dark");
        assert_eq!(t1.final_representation, "VDW");
        assert!(t1.executed_steps[1].detail.contains("zoom=50.00"));
    }

    #[test]
    fn execute_macro_script_end_to_end_load_select_export_in_sandbox() {
        let sandbox = std::env::temp_dir().join(format!("molnova_macro_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sandbox);
        std::fs::create_dir_all(&sandbox).expect("create sandbox");
        std::fs::write(
            sandbox.join("in.xyz"),
            "3\nwater\nO 0.0 0.0 0.0\nH 0.96 0.0 0.0\nH -0.24 0.93 0.0\n",
        )
        .expect("write input xyz");

        let json = r#"{
            "schema_version": "molnova.macro.v1",
            "name": "e2e",
            "commands": [
                {"op": "load", "path": "in.xyz"},
                {"op": "select", "query": "element H"},
                {"op": "export", "kind": "summary_json", "path": "out/summary.json"},
                {"op": "export", "kind": "selection_csv", "path": "out/sel.csv"}
            ]
        }"#;
        let policy = MacroExecutionPolicy {
            sandbox_root: sandbox.clone(),
            allow_side_effects_confirmed: true,
        };
        let (transcript, mol, sel) = execute_macro_script(json, None, &policy).expect("e2e runs");
        assert_eq!(mol.expect("molecule loaded").atoms.len(), 3);
        assert_eq!(sel, vec![1, 2]);
        assert_eq!(transcript.executed_steps.len(), 4);

        let summary = std::fs::read_to_string(sandbox.join("out/summary.json")).expect("summary");
        assert!(summary.contains("\"atom_count\": 3"));
        assert!(summary.contains("\"selected_count\": 2"));

        let csv = std::fs::read_to_string(sandbox.join("out/sel.csv")).expect("csv");
        assert_eq!(csv, "atom_index\n1\n2\n");

        let _ = std::fs::remove_dir_all(&sandbox);
    }
}
