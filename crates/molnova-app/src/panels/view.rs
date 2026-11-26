//! View Panel — 视图预设（Front/Side/Top/Fit）与可序列化相机书签管理（P3-11 契约）
//!
//! - 始终围绕真实分子包围盒居中（绝不硬编码原点）
//! - 支持空分子安全 Fit（无崩溃、无 NaN）与超大坐标球居中
//! - 保存与恢复包含四元数/target/distance/FOV/near/far 的相机书签 JSON，宽高比变化时正确适配
//! - PBC 模型跨盒边界时显式标注“不做自动 unwrap”居中策略

use molnova_core::molecule::Molecule;
use molnova_render::camera::{Camera, CameraBookmark, PresetView, ViewportState};

/// PBC 居中策略显式声明文案（不做自动 unwrap）
pub const PBC_NO_AUTO_UNWRAP_NOTE: &str =
    "PBC Centering: raw bbox center (no automatic coordinate unwrap)";

#[derive(Debug, Default)]
pub struct ViewPanel {
    pub bookmarks: Vec<CameraBookmark>,
    pub bookmark_name_input: String,
    pub active_preset: Option<PresetView>,
    pub last_error: Option<String>,
}

impl ViewPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 提取真实分子包围盒（转换为 f32）；空分子返回 None
    pub fn molecule_bbox(mol: Option<&Molecule>) -> Option<([f32; 3], [f32; 3])> {
        let (min_d, max_d) = mol?.bounding_box()?;
        Some((
            [min_d[0] as f32, min_d[1] as f32, min_d[2] as f32],
            [max_d[0] as f32, max_d[1] as f32, max_d[2] as f32],
        ))
    }

    /// 返回当前分子的 PBC 居中策略标注
    pub fn pbc_centering_note(mol: Option<&Molecule>) -> &'static str {
        if mol.is_some_and(|m| m.cell.is_some()) {
            PBC_NO_AUTO_UNWRAP_NOTE
        } else {
            "Standard bbox centering (non-PBC)"
        }
    }

    /// 应用 Front / Side / Top 视图预设（严格基于真实 scene bbox）
    pub fn apply_preset(
        &mut self,
        camera: &mut Camera,
        preset: PresetView,
        mol: Option<&Molecule>,
    ) {
        let bbox = Self::molecule_bbox(mol);
        camera.apply_preset_for_bbox(preset, bbox);
        self.active_preset = Some(preset);
    }

    /// 执行 Fit（空分子安全复位不崩溃，大坐标球完整居中）
    pub fn apply_fit(&mut self, camera: &mut Camera, mol: Option<&Molecule>) {
        match Self::molecule_bbox(mol) {
            Some((min_b, max_b)) => {
                let n = mol.map(|m| m.atoms.len()).unwrap_or(0);
                camera.fit_aabb(min_b, max_b, n);
            }
            None => {
                camera.fit_aabb([0.0; 3], [0.0; 3], 0);
            }
        }
        self.active_preset = None;
    }

    /// 保存当前相机为命名书签（同名覆盖）
    pub fn save_bookmark(&mut self, name: &str, camera: &Camera) -> Result<CameraBookmark, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            let msg = "Bookmark name cannot be empty".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let bm = camera.to_bookmark(trimmed);
        self.bookmarks.retain(|b| b.name != trimmed);
        self.bookmarks.push(bm.clone());
        self.last_error = None;
        Ok(bm)
    }

    /// 恢复指定名称的相机书签，并按新视口宽高正确适配投影宽高比
    pub fn restore_bookmark(
        &mut self,
        name: &str,
        camera: &mut Camera,
        viewport_size: (u32, u32),
    ) -> Result<(), String> {
        let Some(bm) = self
            .bookmarks
            .iter()
            .find(|b| b.name == name.trim())
            .cloned()
        else {
            let msg = format!("Camera bookmark '{name}' not found");
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        camera.apply_bookmark(&bm, Some(viewport_size))?;
        self.last_error = None;
        Ok(())
    }

    /// 将当前全部书签序列化为 JSON
    pub fn export_bookmarks_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.bookmarks).map_err(|e| e.to_string())
    }

    /// 从 JSON 恢复书签列表
    pub fn import_bookmarks_json(&mut self, json_str: &str) -> Result<usize, String> {
        let parsed: Vec<CameraBookmark> =
            serde_json::from_str(json_str).map_err(|e| format!("Invalid bookmark JSON: {e}"))?;
        let n = parsed.len();
        self.bookmarks = parsed;
        self.last_error = None;
        Ok(n)
    }

    /// 导出可序列化的完整 `ViewportState`
    pub fn capture_viewport_state(
        &self,
        camera: &Camera,
        viewport_size: (u32, u32),
        mol: Option<&Molecule>,
    ) -> ViewportState {
        ViewportState {
            width: viewport_size.0,
            height: viewport_size.1,
            camera: camera.to_bookmark("current_viewport"),
            active_preset: self.active_preset,
            pbc_centering_note: Self::pbc_centering_note(mol).to_string(),
        }
    }

    /// 渲染视图预设与书签面板 UI
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        camera: &mut Camera,
        viewport_size: (u32, u32),
        mol: Option<&Molecule>,
    ) -> bool {
        let mut changed = false;
        ui.collapsing("View Presets & Bookmarks", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Front").clicked() {
                    self.apply_preset(camera, PresetView::Front, mol);
                    changed = true;
                }
                if ui.button("Side").clicked() {
                    self.apply_preset(camera, PresetView::Side, mol);
                    changed = true;
                }
                if ui.button("Top").clicked() {
                    self.apply_preset(camera, PresetView::Top, mol);
                    changed = true;
                }
                if ui.button("Fit").clicked() {
                    self.apply_fit(camera, mol);
                    changed = true;
                }
            });
            ui.small(Self::pbc_centering_note(mol));
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.bookmark_name_input);
                if ui.button("Save Bookmark").clicked() {
                    let name = self.bookmark_name_input.clone();
                    let _ = self.save_bookmark(&name, camera);
                }
            });
            let names: Vec<String> = self.bookmarks.iter().map(|b| b.name.clone()).collect();
            for name in names {
                if ui.button(format!("Load: {name}")).clicked()
                    && self.restore_bookmark(&name, camera, viewport_size).is_ok()
                {
                    changed = true;
                }
            }
            if let Some(ref err) = self.last_error {
                ui.colored_label(egui::Color32::RED, err);
            }
        });
        changed
    }
}
