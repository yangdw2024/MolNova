//! Preset, style, isolation, sample-molecule, and scene-contract serialization
//! helpers for `AppState`.

use crate::i18n::Locale;
use crate::state::{AppState, DisplayMode, LoadStatus};
use molnova_core::atom::AtomId;
use std::path::Path;
use std::sync::Arc;

impl AppState {
    /// 导出当前场景的完整 VMD-Tcl 复现脚本快照
    pub fn generate_scene_tcl_snapshot(&self) -> String {
        let mut out = String::from("# MolNova v4.2 Reproducible Scene Script (VMD-Tcl compatible)\n");
        if self.hide_hydrogens {
            out.push_str("hide element H\n");
        }
        match self.camera.projection {
            molnova_render::camera::ProjectionMode::Orthographic => {
                out.push_str("display projection Orthographic\n");
            }
            molnova_render::camera::ProjectionMode::Perspective => {
                out.push_str("display projection Perspective\n");
            }
        }
        if self.show_unit_cell {
            out.push_str("pbc box -color blue\n");
        }
        if self.multi_layer_enabled && !self.layers.is_empty() {
            out.push_str("mol delrep all top\n");
            for (idx, l) in self.layers.iter().enumerate() {
                if !l.enabled {
                    continue;
                }
                let rep = match l.draw_mode {
                    crate::layers::LayerDrawMode::Licorice => format!("Licorice {:.2}", l.bond_radius),
                    crate::layers::LayerDrawMode::BallStick
                    | crate::layers::LayerDrawMode::Hyperball => "CPK".to_string(),
                    crate::layers::LayerDrawMode::Spacefill => "VDW".to_string(),
                    crate::layers::LayerDrawMode::Wireframe => "Lines 1.0".to_string(),
                    crate::layers::LayerDrawMode::Points => "Points".to_string(),
                    crate::layers::LayerDrawMode::Cartoon => "NewCartoon".to_string(),
                };
                out.push_str(&format!(
                    "# Layer {}: {}\nmol representation {rep}\nmol selection {}\nmol material Transparent {:.2}\nmol addrep top\n",
                    idx + 1,
                    l.name,
                    l.selection_expr,
                    l.opacity
                ));
            }
        }
        out
    }

    /// 聚焦镜头到指定原子索引子集（不修改显隐状态）
    pub fn fit_camera_to_atoms(&mut self, atoms: &[usize]) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        let n = mol.atoms.len();
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for &i in atoms {
            if i < n {
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }
    }

    /// 一键复刻 VMD OSC 形貌经典分层风格（对标 `vmd_osc_style.tcl`）
    pub fn apply_vmd_osc_layers_preset(&mut self) {
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.use_custom_bg = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.hide_hydrogens = true;
        self.show_unit_cell = true;
        self.unit_cell_rgb = [28, 86, 224];
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.outline_strength = 0.25;
        self.fog_density = 0.0;
        self.multi_layer_enabled = true;
        self.layers = vec![
            crate::layers::VisualLayer {
                name: "给体 Donor".to_string(),
                enabled: true,
                selection_expr: "resname DON DO PM6 D18 PT1 PT2 PT3 PT4 PD1 PD2 PD3 PD4".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [0, 64, 230], // VMD 经典给体蓝
                atom_scale: 0.9,
                bond_radius: 0.16,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "受体 Acceptor".to_string(),
                enabled: true,
                selection_expr: "resname ACC AC Y6 FCL IC1 BTP IC2".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [242, 89, 13], // VMD 经典受体橙红
                atom_scale: 0.9,
                bond_radius: 0.16,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "溶剂 Solvent (CF/SOL)".to_string(),
                enabled: true,
                selection_expr: "resname CF CLF SOL HOH WAT".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Wireframe,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [170, 175, 185], // 淡灰弱化溶剂
                atom_scale: 0.5,
                bond_radius: 0.08,
                opacity: 0.35,
            },
            crate::layers::VisualLayer {
                name: "添加剂 Additive (DIO)".to_string(),
                enabled: true,
                selection_expr: "resname DIO CN".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [0, 204, 51], // 鲜绿高亮添加剂
                atom_scale: 1.0,
                bond_radius: 0.24,
                opacity: 1.0,
            },
        ];
        self.pending_upload = true;
        self.status_toast = Some("已应用 VMD OSC 经典分层预设（给体蓝 / 受体橙 / 溶剂灰 / 添加剂绿）".to_string());
    }

    /// 一键应用 VESTA 经典晶体论文风格（VESTA 配色 + 纯白底 + RGB a/b/c 晶胞基矢 + 高明度光影）
    pub fn apply_vesta_crystal_preset(&mut self) {
        self.multi_layer_enabled = false;
        self.licorice_mode = false;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.render_panel.radius_scale = 0.85;
        self.bond_radius = 0.14;
        self.color_palette = molnova_render::colors::ColorPalette::VestaClassic;
        self.shading_style = molnova_render::renderer::ShadingStyle::StudioPbr;
        self.use_custom_bg = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.show_unit_cell = true;
        self.unit_cell_rgb = [55, 65, 81];
        self.outline_strength = 0.15;
        self.specular_strength = 0.65;
        self.ambient_ao = 0.34;
        self.fog_density = 0.0;
        self.pending_upload = true;
        self.status_toast = Some("已应用 VESTA 经典晶体风格（明快白底 + RGB a/b/c 晶胞基矢）".to_string());
    }

    /// 将当前 3D 视口聚焦并孤立显示指定原子子集（供 Dimer 提取一键预览使用）
    pub fn focus_and_isolate_atoms(&mut self, atoms: &[usize]) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        if atoms.is_empty() {
            return;
        }
        let n = mol.atoms.len();
        let keep: std::collections::HashSet<usize> = atoms.iter().copied().collect();
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();

        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for i in 0..n {
            let id = AtomId(i as u32);
            if keep.contains(&i) {
                self.selection.set(id, true);
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            } else {
                self.selection_panel.hidden_atoms.insert(id);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }
        self.pending_upload = true;
    }

    /// 3D 焦点孤立 + 15% 半透明环境分子衬托模式（用于 Dimer 耦合、渗流通道与非共价键定位）
    pub fn isolate_with_ghost_context(&mut self, focus_atoms: &[usize], focus_label: &str) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        if focus_atoms.is_empty() {
            return;
        }
        let n = mol.atoms.len();
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();

        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for &i in focus_atoms {
            if i < n {
                self.selection.set(AtomId(i as u32), true);
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }

        self.multi_layer_enabled = true;
        self.layers = vec![
            crate::layers::VisualLayer {
                name: format!("焦点: {focus_label}"),
                enabled: true,
                selection_expr: "selected".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: false,
                custom_rgb: [56, 189, 248],
                atom_scale: 1.0,
                bond_radius: 0.20,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "周围环境 (15% 透明衬托)".to_string(),
                enabled: true,
                selection_expr: "all".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Wireframe,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [148, 163, 184],
                atom_scale: 0.4,
                bond_radius: 0.08,
                opacity: 0.15,
            },
        ];
        self.pending_upload = true;
    }

    /// 统一处理科学分析工作室发出的 2D↔3D 联动与导出动作
    pub fn apply_studio_action(&mut self, sa: crate::analysis_studio::StudioAction, zh: bool) {
        if sa.legacy.request_open_trajectory {
            self.pending_native_open_trajectory = true;
        }
        if sa.legacy.request_open_xvg {
            self.pending_native_open_xvg = true;
        }
        if let Some(atoms) = sa.legacy.focus_dimer_atoms {
            self.focus_and_isolate_atoms(&atoms);
        }
        if let Some((atoms, lbl)) = sa.isolate_with_ghost {
            self.isolate_with_ghost_context(&atoms, &lbl);
            self.status_toast = Some(if zh {
                format!("已聚焦 `{lbl}` ({} 原子) + 15% 透明背景", atoms.len())
            } else {
                format!("Focused `{lbl}` ({} atoms) + 15% ghost context", atoms.len())
            });
        }
        if let Some((atoms, lbl)) = sa.isolate_plain {
            self.focus_and_isolate_atoms(&atoms);
            self.status_toast = Some(if zh {
                format!("已孤立聚焦 `{lbl}` ({} 原子)", atoms.len())
            } else {
                format!("Isolated `{lbl}` ({} atoms)", atoms.len())
            });
        }
        if sa.legacy.restore_all_visibility {
            self.multi_layer_enabled = false;
            self.dispatch(crate::commands::Command::UnhideAll);
            self.dispatch(crate::commands::Command::FitBounds);
        }
        if let Some(frame_idx) = sa.seek_traj_frame
            && let Some(traj) = &mut self.trajectory
            && traj.seek(frame_idx).is_ok()
        {
            self.timeline_panel.sync_from_cache(traj);
            self.apply_trajectory_frame();
        }
        if let Some(pairs) = sa.map_rmsf_to_3d
            && !pairs.is_empty()
        {
            let mut sorted = pairs.clone();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
            let top_k = (sorted.len() / 4).max(1);
            let hot_atoms: Vec<usize> = sorted.into_iter().take(top_k).map(|(i, _)| i).collect();
            self.isolate_with_ghost_context(&hot_atoms, "Top-25% 高柔性原子 (RMSF)");
        }
        if let Some(exp) = sa.legacy.export_dimer {
            self.pending_export_dimer = Some(exp);
        }
        if let Some(csv) = sa.legacy.export_csv_content {
            self.pending_export_csv = Some(csv);
        }
        if let Some(svg) = sa.export_svg_content {
            self.pending_export_svg = Some(svg);
        }
        if sa.export_g16_bundle {
            self.pending_export_g16_bundle = true;
        }
        if let Some(msg) = sa.legacy.status_message {
            self.status_toast = Some(msg);
        }

        // QC Volume Studio sync
        if sa.qc.request_open_surface_cube {
            self.pending_open_surface_cube = true;
        }
        if sa.qc.request_open_color_cube {
            self.pending_open_color_cube = true;
        }
        if sa.qc.request_locate_multiwfn {
            self.pending_locate_multiwfn = true;
        }
        if sa.qc.request_open_wfn {
            self.pending_open_wfn = true;
        }
        if let Some(task) = sa.qc.run_multiwfn_task {
            self.pending_run_multiwfn = Some(task);
        }
        if sa.qc.rebuild_volume_mesh {
            self.pending_volume_rebuild = true;
        }
        if sa.qc.clear_volume {
            self.qc_studio.surface_grid = None;
            self.qc_studio.color_grid = None;
            self.qc_studio.surface_cube_path = None;
            self.qc_studio.color_cube_path = None;
            self.qc_studio.last_triangle_count = 0;
            self.analysis_studio.esp_stats = None;
            self.analysis_studio.rdg_scatter.clear();
            self.analysis_studio.slice_2d = None;
            self.pending_volume_rebuild = true;
        }
        if sa.qc.apply_vmd_white_paper {
            self.use_custom_bg = false;
            self.backdrop = crate::theme::BackdropPreset::PaperWhite;
            self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
            self.shading_style = molnova_render::renderer::ShadingStyle::StudioPbr;
            self.outline_strength = 0.0;
            self.fog_density = 0.0;
            self.pending_upload = true;
        }
        if let Some((lo, hi)) = sa.sync_rdg_color_range {
            self.qc_studio.color_min_au = lo;
            self.qc_studio.color_max_au = hi;
            self.pending_volume_rebuild = true;
        }
    }

    /// 切换全局主题并同步 `dark_mode` 标志
    pub fn set_ui_theme(&mut self, theme: crate::theme::UiThemePreset) {
        self.ui_theme = theme;
        self.dark_mode = theme.is_dark();
    }

    /// 将当前全部渲染与配色参数保存为命名自定义预设并持久化到磁盘
    pub fn save_current_as_user_preset(&mut self, name: String) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let preset = crate::layers::UserStylePreset {
            name: trimmed.to_string(),
            dark_mode: self.dark_mode,
            use_custom_bg: self.use_custom_bg,
            custom_bg_rgb: self.custom_bg_rgb,
            shading_style: self.shading_style,
            color_palette: self.color_palette,
            outline_strength: self.outline_strength,
            fog_density: self.fog_density,
            specular_strength: self.specular_strength,
            ambient_ao: self.ambient_ao,
            key_light_azimuth_deg: self.key_light_azimuth_deg,
            key_light_elevation_deg: self.key_light_elevation_deg,
            fov_deg: self.fov_deg,
            show_unit_cell: self.show_unit_cell,
            unit_cell_rgb: self.unit_cell_rgb,
            hide_hydrogens: self.hide_hydrogens,
            custom_colors: self.custom_colors.clone(),
            multi_layer_enabled: self.multi_layer_enabled,
            layers: self.layers.clone(),
        };
        if let Some(slot) = self.user_presets.iter_mut().find(|p| p.name == preset.name) {
            *slot = preset;
        } else {
            self.user_presets.push(preset);
        }
        match crate::layers::save_user_presets(&self.user_presets) {
            Ok(()) => {
                self.status_toast = Some(format!("已保存自定义风格预设: {trimmed}"));
            }
            Err(e) => {
                self.status_toast = Some(format!("保存预设失败: {e}"));
            }
        }
    }

    /// 应用已保存的用户自定义风格预设
    pub fn apply_user_preset(&mut self, preset: &crate::layers::UserStylePreset) {
        self.dark_mode = preset.dark_mode;
        self.use_custom_bg = preset.use_custom_bg;
        self.custom_bg_rgb = preset.custom_bg_rgb;
        self.shading_style = preset.shading_style;
        self.color_palette = preset.color_palette;
        self.outline_strength = preset.outline_strength;
        self.fog_density = preset.fog_density;
        self.specular_strength = preset.specular_strength;
        self.ambient_ao = preset.ambient_ao;
        self.key_light_azimuth_deg = preset.key_light_azimuth_deg;
        self.key_light_elevation_deg = preset.key_light_elevation_deg;
        self.fov_deg = preset.fov_deg;
        self.camera.fov_y = self.fov_deg.clamp(15.0, 80.0).to_radians();
        self.show_unit_cell = preset.show_unit_cell;
        self.unit_cell_rgb = preset.unit_cell_rgb;
        self.hide_hydrogens = preset.hide_hydrogens;
        self.custom_colors = preset.custom_colors.clone();
        self.multi_layer_enabled = preset.multi_layer_enabled;
        if !preset.layers.is_empty() {
            self.layers = preset.layers.clone();
        }
        self.pending_upload = true;
    }

    /// 预设 0：顶刊 Journal Glossy CPK + IGMH（精准复现并超越 VMD/Tachyon AO：CPK 0.85 / bond 0.30 / AOChalky + 正交）
    pub fn apply_preset_journal_glossy_cpk_igmh(&mut self) {
        self.dark_mode = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.shading_style = molnova_render::renderer::ShadingStyle::AoChalky;
        self.color_palette = molnova_render::colors::ColorPalette::VestaClassic;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 0.85;
        self.bond_radius = 0.30;
        self.outline_strength = 0.0;
        self.specular_strength = 0.52;
        self.ambient_ao = 0.54;
        self.fog_density = 0.0;
        self.ssao_enabled = true;
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.pending_upload = true;
    }

    /// 预设 1：Nature / JACS 论文白底插画（Goodsell 描边 + 马卡龙 + 正交投影 + 球棍）
    pub fn apply_preset_nature_paper(&mut self) {
        self.dark_mode = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.shading_style = molnova_render::renderer::ShadingStyle::PublicationToon;
        self.color_palette = molnova_render::colors::ColorPalette::PastelGoodsell;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 1.05;
        self.bond_radius = 0.17;
        self.outline_strength = 0.72;
        self.specular_strength = 0.25;
        self.ambient_ao = 0.26;
        self.fog_density = 0.15;
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.pending_upload = true;
    }

    /// 预设 2：ChimeraX 柔光甘草棒（丝滑等径棍棒 + 柔和瓷器阴影 + 轻度描边与深度雾）
    pub fn apply_preset_chimerax_soft(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Obsidian;
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.color_palette = molnova_render::colors::ColorPalette::StudioCpk;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = true;
        self.bond_radius = 0.22;
        self.outline_strength = 0.30;
        self.specular_strength = 0.30;
        self.ambient_ao = 0.28;
        self.fog_density = 0.25;
        self.pending_upload = true;
    }

    /// 预设 3：高光暗夜期刊封面（PyMOL 青绿碳 + 琉璃双高光 + 深空蓝背景 + 深度雾）
    pub fn apply_preset_glossy_cover(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Midnight;
        self.shading_style = molnova_render::renderer::ShadingStyle::GlossyMetallic;
        self.color_palette = molnova_render::colors::ColorPalette::PymolTeal;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 1.0;
        self.bond_radius = 0.15;
        self.outline_strength = 0.0;
        self.specular_strength = 1.15;
        self.ambient_ao = 0.20;
        self.fog_density = 0.30;
        self.camera.projection = molnova_render::camera::ProjectionMode::Perspective;
        self.pending_upload = true;
    }

    /// 预设 4：OSC 给受体相分离形态分析（珊瑚橙 Donor vs 电光青 Acceptor + 范德华 + 晶胞框）
    pub fn apply_preset_osc_morphology(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Obsidian;
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.color_palette = molnova_render::colors::ColorPalette::OscDonorAcceptor;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::Vdw;
        self.display_mode = DisplayMode::Vdw;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 0.95;
        self.outline_strength = 0.18;
        self.specular_strength = 0.28;
        self.ambient_ao = 0.26;
        self.fog_density = 0.35;
        self.show_unit_cell = true;
        self.pending_upload = true;
    }

    /// 切换或关闭分子时统一清零一切单分子衍生状态，防止跨分子残影（保留全局主题/字体/Multiwfn路径偏好）
    pub fn reset_per_molecule_state(&mut self, keep_qc_volume: bool) {
        self.selected_atom = None;
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();
        self.soft_deleted_atoms.clear();
        self.pending_delete_confirmation = None;
        self.measurement_panel.pending_atoms.clear();
        self.measurement_panel.records.clear();
        self.measurement_panel.last_error = None;
        self.trajectory = None;
        self.cached_bbox = None;
        // Clear per-molecule analysis workbench reports
        self.analysis.trajectory_path = None;
        self.analysis.rmsd_report = None;
        self.analysis.rmsf_report = None;
        self.analysis.md_error = None;
        self.analysis.dimer_results.clear();
        self.analysis.active_dimer_index = None;
        self.analysis.dimer_status = None;
        self.analysis.rdf_report = None;
        self.analysis.rdf_error = None;
        // Clear per-molecule Analysis Studio overlays & results
        self.analysis_studio.osc_report = None;
        self.analysis_studio.active_osc_dimer_idx = None;
        self.analysis_studio.osc_error = None;
        self.analysis_studio.rg_report = None;
        self.analysis_studio.msd_report = None;
        self.analysis_studio.geom_report = None;
        self.analysis_studio.noncovalent_report = None;
        self.analysis_studio.density_report = None;
        self.analysis_studio.rdf_cn_report = None;
        self.analysis_studio.esp_stats = None;
        self.analysis_studio.rdg_scatter.clear();
        self.analysis_studio.rdg_brush = None;
        self.analysis_studio.rdg_drag_anchor = None;
        self.analysis_studio.slice_2d = None;
        self.analysis_studio.qc_analysis_error = None;
        // Clear explorer transient state
        self.explorer.micro_env = None;
        self.explorer.sonar_active = false;
        self.explorer.toy_sandbox_enabled = false;
        self.explorer.pbc_ghost_count = 0;
        if !keep_qc_volume {
            self.qc_studio.reset_per_molecule_grids();
            self.pending_volume_rebuild = true;
        }
    }

    /// 加载内置咖啡因 3D 示例分子（一键体验球棍/范德华/拾取/测量）
    pub fn load_sample_caffeine(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        let mol = crate::native_dialog::build_sample_caffeine();
        if let Some((min_b, max_b)) = mol.bounding_box() {
            self.camera.fit_bounds(
                [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32],
                [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32],
            );
        }
        self.secondary_structure = Some(molnova_science::secondary_structure::assign_secondary_structure(&mol));
        self.active_scene = Some(Arc::new(mol));
        self.load_status = LoadStatus::Ready;
        self.reset_per_molecule_state(false);
        self.error_dialog = None;
        self.status_toast = Some(if self.i18n.locale == Locale::ZhCn {
            "已加载内置示例分子：咖啡因 (C8H10N4O2, 24 原子, 25 化学键)".to_string()
        } else {
            "Loaded sample molecule: Caffeine (C8H10N4O2, 24 atoms, 25 bonds)".to_string()
        });
        self.pending_upload = true;
    }


    /// 将当前 3D 场景、相机、多图层与双 Cube 等值面状态序列化为标准 `molnova.scene.v1` JSON
    pub fn generate_scene_v1_json(&self) -> String {
        use crate::layers::LayerDrawMode;
        use crate::qc_studio::QcSurfaceMode;
        use crate::scene_contract::{
            MolNovaSceneV1, SCENE_SCHEMA_V1, ScalarRangeUnit, SceneCameraSpec, SceneInputs,
            SceneLayerSpec, SceneLighting, SceneOverlays, VolumetricModeSpec,
            VolumetricSurfaceSpec,
        };
        use molnova_render::camera::ProjectionMode;
        use molnova_render::volume::SurfaceColorMap;

        let rel_name = |p: &Path| -> String {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("structure.pdb")
                .to_string()
        };

        let mut cubes = Vec::new();
        if self.qc_studio.enabled {
            for slot in self.qc_studio.snapshot_slots() {
                if !slot.enabled {
                    continue;
                }
                let Some(ref sp) = slot.surface_cube_path else {
                    continue;
                };
                let mode = match slot.mode {
                    QcSurfaceMode::DualLobeOrbital => VolumetricModeSpec::DualLobeOrbital,
                    QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction => {
                        VolumetricModeSpec::MappedSurface
                    }
                    QcSurfaceMode::SingleIsosurface => VolumetricModeSpec::SingleIsosurface,
                };
                let cmap = match slot.colormap {
                    SurfaceColorMap::BwrEsp => "bwr",
                    SurfaceColorMap::RwbEsp => "rwb",
                    SurfaceColorMap::BgrRdg => "bgr",
                    SurfaceColorMap::Viridis => "viridis",
                };
                cubes.push(VolumetricSurfaceSpec {
                    label: Some(slot.label),
                    path: rel_name(sp),
                    color_cube: slot.color_cube_path.as_deref().map(rel_name),
                    mode,
                    isovalue: slot.isovalue,
                    colormap: cmap.to_string(),
                    range: Some([slot.color_min_au, slot.color_max_au]),
                    range_unit: ScalarRangeUnit::Au,
                    lobe_colors: Some([
                        format!(
                            "#{:02X}{:02X}{:02X}",
                            slot.pos_lobe_rgb[0], slot.pos_lobe_rgb[1], slot.pos_lobe_rgb[2]
                        ),
                        format!(
                            "#{:02X}{:02X}{:02X}",
                            slot.neg_lobe_rgb[0], slot.neg_lobe_rgb[1], slot.neg_lobe_rgb[2]
                        ),
                    ]),
                    solid_color: Some(format!(
                        "#{:02X}{:02X}{:02X}",
                        slot.solid_rgb[0], slot.solid_rgb[1], slot.solid_rgb[2]
                    )),
                    material: Some("edgy_glass".to_string()),
                    opacity: slot.opacity,
                    import_atoms_if_no_structure: true,
                });
            }
        }

        let layers: Vec<SceneLayerSpec> = self
            .layers
            .iter()
            .map(|l| {
                let st = match l.draw_mode {
                    LayerDrawMode::BallStick => "cpk_ball_stick",
                    LayerDrawMode::Licorice => "licorice",
                    LayerDrawMode::Hyperball => "hyperball",
                    LayerDrawMode::Spacefill => "spacefill",
                    LayerDrawMode::Wireframe => "wireframe",
                    LayerDrawMode::Points => "points",
                    LayerDrawMode::Cartoon => "cartoon",
                };
                let cm = if l.use_custom_color { "uniform" } else { "element" };
                let hex = format!(
                    "#{:02X}{:02X}{:02X}",
                    l.custom_rgb[0], l.custom_rgb[1], l.custom_rgb[2]
                );
                SceneLayerSpec {
                    name: Some(l.name.clone()),
                    selection: l.selection_expr.clone(),
                    style: st.to_string(),
                    color_mode: cm.to_string(),
                    color: if l.use_custom_color { Some(hex) } else { None },
                    ball_scale: Some(l.atom_scale),
                    bond_radius: Some(l.bond_radius),
                    radius_ang: None,
                    material: Some("ao_chalky".to_string()),
                    opacity: l.opacity,
                    enabled: l.enabled,
                }
            })
            .collect();

        let bg = if self.export_transparent_bg || self.export_studio.transparent_bg {
            "transparent".to_string()
        } else if self.use_custom_bg {
            format!(
                "#{:02X}{:02X}{:02X}",
                self.custom_bg_rgb[0], self.custom_bg_rgb[1], self.custom_bg_rgb[2]
            )
        } else if self.dark_mode {
            "dark".to_string()
        } else {
            "white".to_string()
        };

        let proj = match self.camera.projection {
            ProjectionMode::Orthographic => "orthographic",
            ProjectionMode::Perspective => "perspective",
        };

        let scene = MolNovaSceneV1 {
            schema: SCENE_SCHEMA_V1.to_string(),
            style_contract: Some("ecofig.style.v1".to_string()),
            generator: Some(format!("molnova {}", env!("CARGO_PKG_VERSION"))),
            title: Some(self.molecule_name().to_string()),
            preset: Some("journal-glossy-cpk".to_string()),
            background: bg,
            projection: proj.to_string(),
            resolution: [
                self.export_studio.img_width.max(640),
                self.export_studio.img_height.max(360),
            ],
            dpi: self.export_studio.img_dpi.clamp(72, 2400),
            lighting: SceneLighting {
                style: match self.shading_style {
                    molnova_render::renderer::ShadingStyle::AoChalky => "ao-chalky".to_string(),
                    molnova_render::renderer::ShadingStyle::SoftClay => "soft-clay".to_string(),
                    molnova_render::renderer::ShadingStyle::PublicationToon => "toon".to_string(),
                    molnova_render::renderer::ShadingStyle::FlatTechnical => "flat".to_string(),
                    molnova_render::renderer::ShadingStyle::GlossyMetallic => "glossy".to_string(),
                    _ => "ao-glossy-tachyon".to_string(),
                },
                ssao: self.ssao_enabled,
                ao_samples: 16,
                ao_ambient: self.ambient_ao,
                ao_direct: self.specular_strength,
                shadows: Some("soft".to_string()),
                key_light_azimuth_deg: Some(self.key_light_azimuth_deg),
                key_light_elevation_deg: Some(self.key_light_elevation_deg),
                ..SceneLighting::default()
            },
            camera: SceneCameraSpec {
                eye: Some([self.camera.eye.x, self.camera.eye.y, self.camera.eye.z]),
                target: Some([
                    self.camera.target.x,
                    self.camera.target.y,
                    self.camera.target.z,
                ]),
                up: Some([self.camera.up.x, self.camera.up.y, self.camera.up.z]),
                fov_y_deg: Some(self.fov_deg),
                rotate_xyz_deg: [0.0, 0.0, 0.0],
                zoom_scale: None,
                projection: None,
                background: None,
                dpi: None,
            },
            inputs: SceneInputs {
                structure: self.last_attempted_path.as_deref().map(rel_name),
                trajectory: None,
                frame: self
                    .trajectory
                    .as_ref()
                    .map(|t| t.current_index())
                    .unwrap_or(0),
                topology: None,
                volumetric_cubes: cubes,
            },
            layers,
            overlays: SceneOverlays {
                show_unit_cell: self.show_unit_cell,
                show_colorbar: self.qc_studio.show_colorbar_hud,
                show_scale_bar: self.qc_studio.show_scale_bar,
                colorbar_unit: Some("dual_kcal_ev".to_string()),
            },
            tcl_commands: Vec::new(),
        };

        serde_json::to_string_pretty(&scene).unwrap_or_else(|_| "{}".to_string())
    }

}
