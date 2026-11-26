//! Macro Console Panel — 受限 JSON 白名单宏控制台 UI（P6-11）
//!
//! 明确取代任意 Python/Shell 控制台：
//! - 仅接受 `load / select / view / export` 四类白名单 JSON 命令
//! - 执行含副作用 (`load`/`export`) 的宏前在 UI 醒目列出待确认操作并要求勾选确认
//! - 展示带 `molnova_version` 与 `script_sha256` 的可重放执行记录 ([`MacroTranscript`])

use molnova_compat::macros::{
    MacroExecutionPolicy, MacroTranscript, execute_macro_script, parse_macro_script,
    pending_side_effect_summaries,
};
use molnova_core::molecule::Molecule;
use std::path::Path;

#[derive(Debug, Default)]
pub struct MacroConsolePanel {
    pub script_input: String,
    pub confirm_side_effects: bool,
    pub pending_side_effects: Vec<String>,
    pub last_transcript: Option<MacroTranscript>,
    pub last_error: Option<String>,
}

impl MacroConsolePanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 预解析宏并提取副作用清单（供 UI 展示确认提醒）
    pub fn preview_script(&mut self) -> Result<usize, String> {
        match parse_macro_script(&self.script_input) {
            Ok(script) => {
                self.pending_side_effects = pending_side_effect_summaries(&script);
                self.last_error = None;
                Ok(script.commands.len())
            }
            Err(e) => {
                let msg = e.to_string();
                self.pending_side_effects.clear();
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// 在指定沙箱目录内执行当前宏脚本
    pub fn run_macro(
        &mut self,
        sandbox_root: &Path,
        initial_molecule: Option<&Molecule>,
    ) -> Result<(MacroTranscript, Option<Molecule>, Vec<u32>), String> {
        let policy = MacroExecutionPolicy {
            sandbox_root: sandbox_root.to_path_buf(),
            allow_side_effects_confirmed: self.confirm_side_effects,
        };
        match execute_macro_script(&self.script_input, initial_molecule, &policy) {
            Ok((transcript, mol, selected)) => {
                self.last_transcript = Some(transcript.clone());
                self.last_error = None;
                Ok((transcript, mol, selected))
            }
            Err(e) => {
                let msg = e.to_string();
                let _ = self.preview_script();
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// 渲染受限 JSON 宏控制台 egui 面板
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        sandbox_root: &Path,
        active_molecule: Option<&Molecule>,
    ) -> bool {
        let mut executed = false;
        ui.collapsing("Macro Console (JSON Whitelist)", |ui| {
            ui.colored_label(
                egui::Color32::from_rgb(130, 195, 255),
                "Safe Mode: JSON whitelist (load / select / view / export) only. Python & shell execution disabled.",
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.script_input)
                    .desired_rows(6)
                    .code_editor(),
            );

            if !self.pending_side_effects.is_empty() {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 65),
                    format!(
                        "Side-effect commands require confirmation: {}",
                        self.pending_side_effects.join(", ")
                    ),
                );
                ui.checkbox(
                    &mut self.confirm_side_effects,
                    "Confirm sandboxed load/export side effects",
                );
            }

            ui.horizontal(|ui| {
                if ui.button("Validate & Preview").clicked() {
                    let _ = self.preview_script();
                }
                if ui.button("Run Macro").clicked()
                    && self.run_macro(sandbox_root, active_molecule).is_ok()
                {
                    executed = true;
                }
            });

            if let Some(ref err) = self.last_error {
                ui.colored_label(egui::Color32::RED, err);
            }

            if let Some(ref tr) = self.last_transcript {
                ui.separator();
                ui.label(format!(
                    "Transcript: '{}' | MolNova v{} | Selected: {} | StateHash: {}",
                    tr.macro_name,
                    tr.molnova_version,
                    tr.final_selected_count,
                    &tr.deterministic_state_hash[..12.min(tr.deterministic_state_hash.len())]
                ));
                for step in &tr.executed_steps {
                    ui.label(format!(
                        "  [{}] {}: {}",
                        step.step, step.op, step.detail
                    ));
                }
            }
        });
        executed
    }
}

#[cfg(test)]
mod verify_p6_11_tests {
    use super::*;
    use molnova_compat::macros::{
        MACRO_SCHEMA_VERSION, MacroError, execute_macro_script, parse_macro_script,
    };
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };

    #[test]
    fn verify_p6_11_macro_whitelist_deterministic_replay_sandbox_and_console_ui() {
        let sandbox =
            std::env::temp_dir().join(format!("molnova_p6_11_sandbox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sandbox);
        std::fs::create_dir_all(&sandbox).expect("create sandbox dir");
        let xyz_path = sandbox.join("sample.xyz");
        std::fs::write(
            &xyz_path,
            "4\nEthanol core\nC 0.0 0.0 0.0\nC 1.5 0.0 0.0\nO 2.2 1.2 0.0\nN -1.2 0.5 0.0\n",
        )
        .unwrap();

        let valid_macro = format!(
            r#"{{
  "schema_version": "{MACRO_SCHEMA_VERSION}",
  "name": "Reproducible_Analysis_Macro",
  "limits": {{ "max_commands": 16, "max_runtime_ms": 2000, "max_memory_mb": 128 }},
  "commands": [
    {{ "op": "load", "path": "sample.xyz" }},
    {{ "op": "select", "query": "element C or element N" }},
    {{ "op": "view", "preset": "Front", "representation": "BallStick", "orbit_yaw_deg": 35.0 }},
    {{ "op": "export", "kind": "summary_json", "path": "out/result.json" }}
  ]
}}"#
        );

        // 1. 副作用 UI 确认门禁：未勾选确认前必须明确提示并暂停执行
        let mut panel = MacroConsolePanel::new();
        panel.script_input = valid_macro.clone();
        assert_eq!(panel.preview_script().unwrap(), 4);
        assert_eq!(panel.pending_side_effects.len(), 2); // load + export

        let err_unconfirmed = panel
            .run_macro(&sandbox, None)
            .expect_err("side-effect macro without confirmation must be blocked");
        assert!(err_unconfirmed.contains("confirmation required"));

        // 2. 正例：开启 UI 确认后连续两次重放，结果与确定性状态哈希完全一致
        panel.confirm_side_effects = true;
        let (tr1, mol1, sel1) = panel
            .run_macro(&sandbox, None)
            .expect("confirmed valid macro run 1");
        let (tr2, _mol2, sel2) = panel
            .run_macro(&sandbox, None)
            .expect("confirmed valid macro run 2");

        assert_eq!(
            tr1, tr2,
            "replaying identical macro must yield identical transcript"
        );
        assert_eq!(sel1, sel2);
        assert_eq!(tr1.final_selected_count, 3); // 2 C + 1 N
        assert_eq!(tr1.molnova_version, env!("CARGO_PKG_VERSION"));
        assert!(sandbox.join("out/result.json").exists());

        // 3. 反例 A：任意 Python / Shell 命令执行必须严格拒绝
        let forbidden_macros = [
            format!(
                r#"{{"schema_version":"{MACRO_SCHEMA_VERSION}","name":"bad1","commands":[{{"op":"exec","cmd":"whoami"}}]}}"#
            ),
            format!(
                r#"{{"schema_version":"{MACRO_SCHEMA_VERSION}","name":"bad2","commands":[{{"op":"python","code":"import os; os.system('calc')"}}]}}"#
            ),
            format!(
                r#"{{"schema_version":"{MACRO_SCHEMA_VERSION}","name":"bad3","commands":[{{"op":"shell","cmd":"rm -rf /"}}]}}"#
            ),
        ];
        for bad in &forbidden_macros {
            let err = parse_macro_script(bad).expect_err("non-whitelisted op must fail");
            assert!(matches!(err, MacroError::SchemaInvalid(_)));
        }

        // 4. 反例 B：尝试访问沙箱外任意文件（路径穿越 / 绝对路径）必须被拒绝
        let policy_confirmed = MacroExecutionPolicy {
            sandbox_root: sandbox.clone(),
            allow_side_effects_confirmed: true,
        };
        let escape_paths = [
            "../secret.txt",
            "..\\..\\Windows\\System32\\cmd.exe",
            "C:\\Windows\\win.ini",
            "/etc/passwd",
        ];
        for p in escape_paths {
            let bad_load = serde_json::json!({
                "schema_version": MACRO_SCHEMA_VERSION,
                "name": "escape_attempt",
                "commands": [{ "op": "load", "path": p }]
            })
            .to_string();
            let err = execute_macro_script(&bad_load, None, &policy_confirmed)
                .expect_err("sandbox escape must be blocked");
            assert!(
                matches!(err, MacroError::SandboxViolation { .. }),
                "expected SandboxViolation for '{p}', got {err:?}"
            );
        }

        // 5. 反例 C：超步数限制必须被拒绝
        let over_limit = serde_json::json!({
            "schema_version": MACRO_SCHEMA_VERSION,
            "name": "too_many",
            "limits": { "max_commands": 1 },
            "commands": [
                { "op": "view", "preset": "Top" },
                { "op": "view", "preset": "Front" }
            ]
        })
        .to_string();
        assert!(matches!(
            parse_macro_script(&over_limit),
            Err(MacroError::CommandLimitExceeded { .. })
        ));

        // 6. 真实 egui MacroConsolePanel 渲染 + GPU 960x540 渲染加载的分子 -> scene.png
        let loaded_mol = mol1.expect("macro loaded molecule");
        let egui_ctx = egui::Context::default();
        let mut out = egui_ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::Panel::right("p6_11_console_panel").show(ctx, |ui| {
                panel.ui(ui, &sandbox, Some(&loaded_mol));
            });
        });
        out.textures_delta.clear();

        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &loaded_mol).expect("upload macro scene");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.6, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-11 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_11_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_11_scene.png");
        assert!(out_png.exists());
    }
}
