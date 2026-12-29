//! Prepared-scene preloading and native file-dialog request handlers for `MolNovaWindowApp`.

use crate::{LoadStatus, MolNovaWindowApp};
use molnova_render::bonds::GpuBondBuffer;
use std::path::PathBuf;
use std::sync::Arc;

impl MolNovaWindowApp {
    /// 将预加载的 `molnova.scene.v1` 场景包同步至 AppState、QcVolumeStudio 与 GPU 缓冲区
    pub fn apply_prepared_scene(&mut self, bundle: crate::scene_contract::PreparedSceneBundle) {
        use crate::scene_contract::ResolvedBackground;

        let has_mol = !bundle.molecule.atoms.is_empty();
        if has_mol {
            let _ = self.app.on_load_result(Ok(bundle.molecule));
            self.app.last_attempted_path = bundle.source_path.clone();
        }
        if let Some(traj_cache) = bundle.trajectory_cache {
            self.app.timeline_panel.sync_from_cache(&traj_cache);
            self.app.trajectory = Some(traj_cache);
        }

        self.app.layers = bundle.resolved_layers;
        self.app.multi_layer_enabled = !self.app.layers.is_empty();
        self.app.shading_style = bundle.shading_style;
        self.app.ssao_enabled = bundle.ssao_enabled;
        self.app.ambient_ao = bundle.ambient_ao;
        self.app.specular_strength = bundle.specular_strength;
        self.app.show_unit_cell = bundle.spec.overlays.show_unit_cell;
        self.app.camera.projection = bundle.projection;
        if let Some(az) = bundle.spec.lighting.key_light_azimuth_deg {
            self.app.key_light_azimuth_deg = az;
        }
        if let Some(el) = bundle.spec.lighting.key_light_elevation_deg {
            self.app.key_light_elevation_deg = el;
        }
        if let Some(fov) = bundle.spec.camera.fov_y_deg {
            self.app.fov_deg = fov.clamp(15.0, 80.0);
            self.app.camera.fov_y = self.app.fov_deg.to_radians();
        }
        match bundle.background {
            ResolvedBackground::Transparent => {
                self.app.export_transparent_bg = true;
                self.app.use_custom_bg = true;
                self.app.custom_bg_rgb = [255, 255, 255];
            }
            ResolvedBackground::SolidRgb(rgb) => {
                self.app.export_transparent_bg = false;
                self.app.use_custom_bg = true;
                self.app.custom_bg_rgb = rgb;
            }
        }
        self.app.export_studio.img_width = bundle.spec.resolution[0];
        self.app.export_studio.img_height = bundle.spec.resolution[1];
        self.app.export_studio.img_dpi = bundle.spec.dpi;
        self.app.export_studio.transparent_bg =
            matches!(bundle.background, ResolvedBackground::Transparent);

        // 同步全部体数据网格槽位至右侧 QcVolumeStudio 面板（支持多槽位独立滑块调节与合并 WBOIT 渲染）
        if !bundle.loaded_volumes.is_empty() {
            self.app
                .qc_studio
                .load_slots_from_entries(&bundle.loaded_volumes);
            self.app.qc_studio.show_colorbar_hud = bundle.spec.overlays.show_colorbar
                || bundle.loaded_volumes.iter().any(|v| v.color_grid.is_some());
            self.app.qc_studio.show_scale_bar = bundle.spec.overlays.show_scale_bar;
        }

        // 若 GPU 已就绪，直接在首帧显窗前完成多图层（含 Cartoon 飘带）与多等值面网格上传
        if let Some(ctx) = &self.render_ctx {
            if let Some(mol) = &self.app.active_scene {
                let empty_set = std::collections::BTreeSet::new();
                let cm = crate::layers::compile_cartoon_layers_to_gpu(
                    &ctx.device,
                    mol,
                    &self.app.layers,
                    &self.app.custom_colors,
                    None,
                    &empty_set,
                    &empty_set,
                );
                if let Some(r) = &mut self.renderer {
                    r.set_cartoon_mesh(cm);
                } else {
                    self.pending_cartoon_mesh = cm;
                }
                if let Ok((sc, bd)) = crate::layers::compile_layers_to_gpu(
                    &ctx.device,
                    &ctx.queue,
                    mol,
                    &self.app.layers,
                    &self.app.custom_colors,
                    None,
                    &empty_set,
                    &empty_set,
                    self.app.hide_hydrogens,
                ) {
                    let b = if sc.atom_count > 0 {
                        sc.bounds
                    } else if let Some((mn, mx)) = mol.bounding_box() {
                        (
                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                        )
                    } else {
                        sc.bounds
                    };
                    self.app.camera.fit_bounds(b.0, b.1);
                    self.gpu_scene = Some(sc);
                    self.gpu_bonds = Some(bd);
                    self.app.pending_upload = false;
                }
                let cell_col = molnova_render::colors::srgb_to_linear_rgb(
                    self.app.unit_cell_rgb[0],
                    self.app.unit_cell_rgb[1],
                    self.app.unit_cell_rgb[2],
                );
                self.gpu_unit_cell = mol
                    .cell
                    .as_ref()
                    .map(|c| GpuBondBuffer::from_unit_cell(&ctx.device, c, cell_col));
            }
            if !bundle.loaded_volumes.is_empty() {
                self.gpu_volume = self.app.qc_studio.build_gpu_mesh(&ctx.device);
                self.app.pending_volume_rebuild = false;
            }
        }

        if let (Some(eye), Some(tgt)) = (bundle.spec.camera.eye, bundle.spec.camera.target) {
            self.app.camera.eye = nalgebra::Point3::new(eye[0], eye[1], eye[2]);
            self.app.camera.target = nalgebra::Point3::new(tgt[0], tgt[1], tgt[2]);
            if let Some(up) = bundle.spec.camera.up {
                self.app.camera.up = nalgebra::Vector3::new(up[0], up[1], up[2]);
            }
        }
        let rot = bundle.spec.camera.rotate_xyz_deg;
        if rot[0].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([1.0, 0.0, 0.0], rot[0]);
        }
        if rot[1].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([0.0, 1.0, 0.0], rot[1]);
        }
        if rot[2].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([0.0, 0.0, 1.0], rot[2]);
        }
        if let Some(z) = bundle.spec.camera.zoom_scale {
            self.app.camera.scale_view_by(z);
        }
        for cmd in &bundle.spec.tcl_commands {
            crate::vmd_tcl::execute_tcl_script(&mut self.app, cmd);
        }
    }


    pub(crate) fn process_pending_file_dialogs(&mut self) {
                // 处理来自菜单/工具栏/欢迎页的原生 Windows 文件对话框请求
                if self.app.pending_native_open {
                    self.app.pending_native_open = false;
                    if let Some(path) = crate::native_dialog::pick_open_molecular_file() {
                        self.app.open_file(path);
                    }
                }
                if self.app.pending_native_open_additional_model {
                    self.app.pending_native_open_additional_model = false;
                    if let Some(path) = crate::native_dialog::pick_open_molecular_file() {
                        self.app.sync_active_model_into_registry();
                        match molnova_io::load::load_file(&path) {
                            Ok(mol) => {
                                let label = path
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("model")
                                    .to_string();
                                let atom_count = mol.atom_count();
                                self.app.models.push_model(
                                    label.clone(),
                                    std::sync::Arc::new(mol),
                                    Some(path.clone()),
                                );
                                self.app.status_toast = Some(format!(
                                    "已加载对比模型: {label} ({atom_count} 原子)"
                                ));
                                self.app.pending_upload = true;
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("加载对比模型失败: {e}"));
                            }
                        }
                    }
                }
                if self.app.pending_native_save_project {
                    self.app.pending_native_save_project = false;
                    if let Some(path) = crate::native_dialog::pick_save_project_file() {
                        let snapshot = serde_json::json!({
                            "schema": "molnova.project.v1",
                            "product": crate::about::PRODUCT_NAME,
                            "molecule_name": self.app.molecule_name(),
                            "source": self.app.last_attempted_path.as_ref().map(|p| p.display().to_string()),
                            "atom_count": self.app.atom_count(),
                            "display_mode": format!("{:?}", self.app.display_mode),
                            "camera": {
                                "eye": [self.app.camera.eye.x, self.app.camera.eye.y, self.app.camera.eye.z],
                                "target": [self.app.camera.target.x, self.app.camera.target.y, self.app.camera.target.z],
                                "up": [self.app.camera.up.x, self.app.camera.up.y, self.app.camera.up.z],
                            },
                            "selected_atoms": self.app.selection.iter().map(|a| a.0).collect::<Vec<_>>(),
                        });
                        match serde_json::to_vec_pretty(&snapshot)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                crate::recent::atomic_save_bytes(&path, &bytes, true)
                                    .map(|_| ())
                            }) {
                            Ok(()) => {
                                self.app.status_toast = Some(format!("Saved: {}", path.display()));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("Save failed: {e}"));
                            }
                        }
                    }
                }

                if self.app.pending_native_open_trajectory {
                    self.app.pending_native_open_trajectory = false;
                    if let Some(path) = crate::native_dialog::pick_open_trajectory_file() {
                        match crate::analysis::open_trajectory_file(&path) {
                            Ok(cache) => {
                                let total = cache.frame_count();
                                let atoms = cache.atom_count();
                                self.app.timeline_panel.sync_from_cache(&cache);
                                self.app.trajectory = Some(cache);
                                self.app.analysis.trajectory_path = Some(path.clone());
                                self.app.analysis.md_error = None;
                                self.app.show_timeline_dock = true;
                                self.app.apply_trajectory_frame();
                                self.app.status_toast = Some(format!(
                                    "已加载轨迹: {} ({total} 帧, {atoms} 原子)",
                                    path.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("trajectory")
                                ));
                                self.app.pending_upload = true;
                            }
                            Err(e) => {
                                self.app.analysis.md_error = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_native_open_xvg {
                    self.app.pending_native_open_xvg = false;
                    if let Some(path) = crate::native_dialog::pick_open_xvg_file() {
                        match crate::analysis::load_xvg_from_path(&path) {
                            Ok(ds) => {
                                self.app.analysis.xvg_path = Some(path.clone());
                                self.app.analysis.xvg_dataset = Some(ds);
                                self.app.analysis.xvg_error = None;
                                self.app.status_toast = Some(format!(
                                    "已加载 XVG 曲线: {}",
                                    path.display()
                                ));
                            }
                            Err(e) => {
                                self.app.analysis.xvg_error = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if let Some((dimer_idx, fmt)) = self.app.pending_export_dimer.take()
                    && let Some(mol) = self.app.active_scene.as_deref()
                    && let Some(dimer) = self.app.analysis.dimer_results.get(dimer_idx)
                    && let Some(path) = crate::native_dialog::pick_save_structure_file(fmt.ext())
                {
                    let text = crate::analysis::format_dimer_export(
                        mol,
                        dimer,
                        fmt,
                        self.app.analysis.dimer_use_pbc,
                        &self.app.analysis.gjf_route_card,
                        self.app.analysis.gjf_charge,
                        self.app.analysis.gjf_multiplicity,
                    );
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!(
                                "已导出 PBC 解缠 Dimer: {}",
                                path.display()
                            ));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("Dimer 导出失败: {e}"));
                        }
                    }
                }
                if let Some(csv) = self.app.pending_export_csv.take()
                    && let Some(path) = crate::native_dialog::pick_save_csv_file()
                {
                    match std::fs::write(&path, csv.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!("已导出 CSV: {}", path.display()));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("CSV 导出失败: {e}"));
                        }
                    }
                }
                if let Some(svg) = self.app.pending_export_svg.take()
                    && let Some(path) = crate::native_dialog::pick_save_svg_file()
                {
                    match std::fs::write(&path, svg.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!("已导出矢量 SVG: {}", path.display()));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("SVG 导出失败: {e}"));
                        }
                    }
                }
                if self.app.pending_export_g16_bundle {
                    self.app.pending_export_g16_bundle = false;
                    if let (Some(mol), Some(rep)) = (
                        self.app.active_scene.as_deref(),
                        self.app.analysis_studio.osc_report.as_ref(),
                    ) && let Some(anchor) = crate::native_dialog::pick_save_gjf_bundle_anchor()
                    {
                        let filter = self.app.analysis_studio.dimer_kind_filter;
                        let dimers: Vec<&molnova_science::advanced_analysis::OscDimerEntry> = rep
                            .dimers
                            .iter()
                            .filter(|d| filter.is_none_or(|k| d.kind == k))
                            .collect();
                        let stem = anchor
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("molnova");
                        let out_dir = anchor
                            .parent()
                            .unwrap_or(std::path::Path::new("."))
                            .join(format!("{stem}_g16_coupling"));
                        match molnova_science::advanced_analysis::write_g16_coupling_bundle(
                            mol,
                            &dimers,
                            &out_dir,
                            &self.app.analysis.gjf_route_card,
                            self.app.analysis.gjf_charge,
                            self.app.analysis.gjf_multiplicity,
                            self.app.analysis_studio.use_pbc,
                        ) {
                            Ok(n) => {
                                self.app.status_toast = Some(format!(
                                    "已批量生成 {n} 组 Gaussian 16 耦合 3-SP 任务至: {}",
                                    out_dir.display()
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("G16 耦合包生成失败: {e}"));
                            }
                        }
                    }
                }

                if self.app.pending_native_open_font {
                    self.app.pending_native_open_font = false;
                    if let Some(path) = crate::native_dialog::pick_open_font_file() {
                        match crate::i18n::install_custom_font_file(&self.egui_ctx, &path) {
                            Ok(_) => {
                                self.app.custom_font_path = Some(path.clone());
                                self.last_custom_font = Some(path.clone());
                                self.app.status_toast = Some(format!(
                                    "已加载自定义字体: {}",
                                    path.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("font")
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_open_surface_cube {
                    self.app.pending_open_surface_cube = false;
                    if let Some(path) = crate::native_dialog::pick_open_cube_file(
                        "Open Surface / Orbital Gaussian CUBE - MolNova",
                    ) {
                        match crate::qc_studio::load_cube_from_file(&path) {
                            Ok((cube, mol_opt)) => {
                                self.app.qc_studio.surface_grid = Some(cube.grid);
                                self.app.qc_studio.surface_cube_path = Some(path.clone());
                                if self.app.qc_studio.import_cube_molecule
                                    && let Some(mol) = mol_opt
                                {
                                    let bbox = mol.bounding_box();
                                    self.app.active_scene = Some(Arc::new(mol));
                                    self.app.load_status = LoadStatus::Ready;
                                    self.app.load_generation = self.app.load_generation.wrapping_add(1);
                                    self.app.reset_per_molecule_state(true);
                                    if let Some((mn, mx)) = bbox {
                                        self.app.camera.fit_bounds(
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        );
                                    }
                                    self.app.pending_upload = true;
                                }
                                self.app.pending_volume_rebuild = true;
                                self.app.status_toast = Some(format!(
                                    "已加载主 Cube: {}",
                                    path.file_name().and_then(|n| n.to_str()).unwrap_or("cube")
                                ));
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_open_color_cube {
                    self.app.pending_open_color_cube = false;
                    if let Some(path) = crate::native_dialog::pick_open_cube_file(
                        "Open Mapping CUBE (ESP / func1) - MolNova",
                    ) {
                        match crate::qc_studio::load_cube_from_file(&path) {
                            Ok((cube, _)) => {
                                self.app.qc_studio.color_grid = Some(cube.grid);
                                self.app.qc_studio.color_cube_path = Some(path.clone());
                                self.app.pending_volume_rebuild = true;
                                self.app.status_toast = Some(format!(
                                    "已加载映射着色 Cube: {}",
                                    path.file_name().and_then(|n| n.to_str()).unwrap_or("color.cub")
                                ));
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_locate_multiwfn {
                    self.app.pending_locate_multiwfn = false;
                    if let Some(path) = crate::native_dialog::pick_open_exe_file() {
                        self.app.qc_studio.multiwfn_bin = Some(path.clone());
                        self.app.qc_studio.status_msg = Some(format!(
                            "已绑定 Multiwfn: {}",
                            path.display()
                        ));
                    }
                }
                if self.app.pending_open_wfn {
                    self.app.pending_open_wfn = false;
                    if let Some(path) = crate::native_dialog::pick_open_wfn_file() {
                        self.app.qc_studio.wfn_path = Some(path.clone());
                        self.app.qc_studio.status_msg = Some(format!(
                            "已选择波函数: {}",
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("wfn")
                        ));
                    }
                }
                if self.app.pending_open_tcl {
                    self.app.pending_open_tcl = false;
                    if let Some(path) = crate::native_dialog::pick_open_tcl_file() {
                        match crate::vmd_tcl::run_tcl_file(&mut self.app, &path) {
                            Ok(n) => {
                                self.app.show_tcl_console = true;
                                self.app.status_toast = Some(format!(
                                    "已执行 Tcl 脚本（{n} 条指令）: {}",
                                    path.file_name().and_then(|s| s.to_str()).unwrap_or("script.tcl")
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if let Some(task) = self.app.pending_run_multiwfn.take()
                    && let Err(e) = self.app.qc_studio.start_multiwfn_job(task)
                {
                    self.app.qc_studio.status_msg = Some(e.clone());
                    self.app.status_toast = Some(e);
                }
                if self.app.qc_studio.is_multiwfn_running() {
                    if let Some(res) = self.app.qc_studio.poll_multiwfn_job() {
                        match res {
                            Ok(out) => {
                                self.app.qc_studio.surface_grid = Some(out.surface_cube.grid);
                                self.app.qc_studio.surface_cube_path =
                                    Some(PathBuf::from(&out.surface_name));
                                if let Some(mol) = out.surface_mol {
                                    let bbox = mol.bounding_box();
                                    self.app.active_scene = Some(Arc::new(mol));
                                    self.app.load_status = LoadStatus::Ready;
                                    self.app.load_generation =
                                        self.app.load_generation.wrapping_add(1);
                                    self.app.reset_per_molecule_state(true);
                                    if let Some((mn, mx)) = bbox {
                                        self.app.camera.fit_bounds(
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        );
                                    }
                                    self.app.pending_upload = true;
                                }
                                if let (Some(cn), Some(col_cube)) = (out.color_name, out.color_cube)
                                {
                                    self.app.qc_studio.color_grid = Some(col_cube.grid);
                                    self.app.qc_studio.color_cube_path = Some(PathBuf::from(cn));
                                } else {
                                    self.app.qc_studio.color_grid = None;
                                    self.app.qc_studio.color_cube_path = None;
                                }
                                match out.task {
                                    crate::qc_studio::MultiwfnPresetTask::HomoOrbital
                                    | crate::qc_studio::MultiwfnPresetTask::LumoOrbital => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::DualLobeOrbital,
                                        );
                                    }
                                    crate::qc_studio::MultiwfnPresetTask::EspSurface => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::EspMappedSurface,
                                        );
                                    }
                                    crate::qc_studio::MultiwfnPresetTask::RdgNci => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::RdgWeakInteraction,
                                        );
                                    }
                                }
                                self.app.pending_volume_rebuild = true;
                                let msg = if let Some(warn) = out.version_warning {
                                    format!("Multiwfn 计算完成并已加载 3D 等值面。提示：{warn}")
                                } else {
                                    "Multiwfn 计算完成并已自动加载 3D 等值面！".to_string()
                                };
                                self.app.qc_studio.status_msg = Some(msg.clone());
                                self.app.status_toast = Some(msg);
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    } else if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }

                // Invalidate GPU/explorer/IMD/sandbox caches whenever the active molecule generation changes.
                if self.app.load_generation != self.last_synced_generation {
                    self.last_synced_generation = self.app.load_generation;
                    self.explorer_octree_cache = None;
                    self.explorer_fast_path = None;
                    self.prev_traj_positions = None;
                    self.last_osc_mask_is_real = false;
                    self.last_imd_frame_seq = 0;
                    self.toy_sandbox = molnova_science::imd::ToyRelaxationSandbox::default();
                    if self.imd_client.is_active() {
                        self.imd_client.disconnect();
                    }
                    self.app.explorer.imd_connected = false;
                }

    }
}
