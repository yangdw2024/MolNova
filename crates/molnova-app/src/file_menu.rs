//! File Menu & Format Registry Import Controller (P6-01)
//!
//! 统一封装桌面端“打开分子/结构”菜单与 `FormatRegistry` 多格式探测路由：
//! - 列出全部已注册格式及其准确能力标记（仅展示实际实现的格式）
//! - 扩展名不可信时通过魔数/内容嗅探探测并经由 `AtomBatchSink` 流式导入
//! - 遇到未知格式时展示可读的支持格式清单，绝不崩溃

use molnova_compat::{
    FormatDescriptor, FormatId, FormatRegistry, ImportError, import_to_atom_batch_sink,
};
use molnova_core::molecule::Molecule;
use molnova_io::streaming::MoleculeSink;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// 文件菜单导入状态与诊断提示
#[derive(Debug, Clone, Default)]
pub struct FileMenuState {
    pub last_detected_format: Option<FormatId>,
    pub last_atoms_imported: u64,
    pub last_unsupported_message: Option<String>,
    pub last_error: Option<String>,
}

/// 桌面端文件打开菜单控制器
#[derive(Debug, Clone, Default)]
pub struct FileMenuController {
    pub state: FileMenuState,
}

impl FileMenuController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回所有已注册的格式与能力矩阵
    pub fn supported_formats(&self) -> Vec<FormatDescriptor> {
        FormatRegistry::registered_formats()
    }

    /// 通过 `FormatRegistry` + `AtomBatchSink` 导入任意受支持结构文件（支持进度与取消）
    pub fn open_file_via_registry(
        &mut self,
        path: &Path,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<(FormatId, Molecule), ImportError> {
        self.state.last_unsupported_message = None;
        self.state.last_error = None;
        self.state.last_atoms_imported = 0;

        let mut sink = MoleculeSink::new();
        let mut last_count = 0u64;
        let mut wrapped_progress = |count: u64| {
            last_count = count;
            on_progress(count);
        };

        match import_to_atom_batch_sink(path, &mut sink, cancel, &mut wrapped_progress) {
            Ok((fmt, _summary)) => {
                self.state.last_detected_format = Some(fmt);
                self.state.last_atoms_imported = last_count.max(sink.molecule.atoms.len() as u64);
                Ok((fmt, sink.molecule))
            }
            Err(err) => {
                match &err {
                    ImportError::UnsupportedFormat { supported_list, .. } => {
                        self.state.last_detected_format = Some(FormatId::Unknown);
                        self.state.last_unsupported_message = Some(format!(
                            "Unsupported file format.\nSupported formats:\n{supported_list}"
                        ));
                    }
                    _ => {
                        self.state.last_error = Some(err.to_string());
                    }
                }
                Err(err)
            }
        }
    }

    /// 渲染文件菜单的格式能力清单与未知格式诊断提示
    pub fn ui(&self, ui: &mut egui::Ui) {
        ui.heading("File Import & Format Registry");
        if let Some(fmt) = self.state.last_detected_format {
            ui.label(format!(
                "Last Detected Format: {} (atoms={})",
                fmt.name(),
                self.state.last_atoms_imported
            ));
        }
        if let Some(msg) = &self.state.last_unsupported_message {
            ui.colored_label(egui::Color32::from_rgb(255, 180, 70), msg);
        }
        if let Some(err) = &self.state.last_error {
            ui.colored_label(egui::Color32::from_rgb(255, 100, 100), err);
        }
        ui.separator();
        ui.label("Registered Formats & Capabilities:");
        for desc in self.supported_formats() {
            let caps = desc.capabilities;
            ui.label(format!(
                "- {} [{}] | atoms:{} bonds:{} cell:{} charges:{} frames:{}",
                desc.display_name,
                desc.extensions.join(","),
                caps.can_read_atoms,
                caps.can_read_bonds,
                caps.can_read_cell,
                caps.can_read_charges,
                caps.can_read_multiple_frames,
            ));
        }
    }
}

#[cfg(test)]
mod verify_p6_01_tests {
    use super::*;
    use molnova_compat::SupportedFormat;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::{RepresentationMode, SceneRenderer};
    use molnova_render::upload::GpuScene;

    #[test]
    fn verify_p6_01_renamed_txt_magic_sniffing_atom_batch_sink_and_cancel() {
        let dir = std::env::temp_dir().join("molnova_p6_01_test_files");
        let _ = std::fs::create_dir_all(&dir);

        // 1. 正例：XYZ / PDB / MOL2 / 二进制 TRR / 二进制 MRC 重命名为 .txt 仍可可靠探测
        let xyz_txt = dir.join("water_renamed.txt");
        std::fs::write(
            &xyz_txt,
            "3\nWater molecule\nO  0.000  0.000  0.000\nH  0.757  0.586  0.000\nH -0.757  0.586  0.000\n",
        )
        .unwrap();
        assert_eq!(
            FormatRegistry::detect_file(&xyz_txt).unwrap(),
            SupportedFormat::Xyz
        );

        let pdb_txt = dir.join("protein_renamed.txt");
        std::fs::write(
            &pdb_txt,
            "HEADER    TEST\nATOM      1  CA  ALA A   1       1.000   2.000   3.000  1.00 20.00           C  \nEND\n",
        )
        .unwrap();
        assert_eq!(
            FormatRegistry::detect_file(&pdb_txt).unwrap(),
            SupportedFormat::Pdb
        );

        let mol2_txt = dir.join("ligand_renamed.txt");
        std::fs::write(
            &mol2_txt,
            "@<TRIPOS>MOLECULE\nBENZENE\n 1 0 0 0 0\nSMALL\nNO_CHARGES\n@<TRIPOS>ATOM\n 1 C1 0.0 0.0 0.0 C.ar 1 BNZ 0.0\n",
        )
        .unwrap();
        assert_eq!(
            FormatRegistry::detect_file(&mol2_txt).unwrap(),
            SupportedFormat::Mol2
        );

        let trr_txt = dir.join("traj_renamed.txt");
        std::fs::write(&trr_txt, 1993u32.to_be_bytes()).unwrap();
        assert_eq!(
            FormatRegistry::detect_file(&trr_txt).unwrap(),
            SupportedFormat::Trr
        );

        let mut mrc_bytes = vec![0u8; 256];
        mrc_bytes[208..212].copy_from_slice(b"MAP ");
        let mrc_txt = dir.join("density_renamed.txt");
        std::fs::write(&mrc_txt, &mrc_bytes).unwrap();
        assert_eq!(
            FormatRegistry::detect_file(&mrc_txt).unwrap(),
            SupportedFormat::Mrc
        );

        // 2. 通过 FileMenuController + AtomBatchSink 导入重命名 .txt 的 XYZ 并触发进度回调
        let mut menu = FileMenuController::new();
        let cancel = AtomicBool::new(false);
        let mut progress_hits = 0usize;
        let (fmt, mol) = menu
            .open_file_via_registry(&xyz_txt, &cancel, &mut |_n| progress_hits += 1)
            .expect("import renamed XYZ via AtomBatchSink");
        assert_eq!(fmt, SupportedFormat::Xyz);
        assert_eq!(mol.atoms.len(), 3);
        assert!(progress_hits >= 1);
        assert!(mol.source_sha256.is_some());

        // 3. 边界：协作取消标志置位时优雅中断
        let cancelled = AtomicBool::new(true);
        let cancel_res = menu.open_file_via_registry(&xyz_txt, &cancelled, &mut |_| {});
        assert!(matches!(cancel_res, Err(ImportError::Cancelled { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_p6_01_unknown_format_lists_supported_and_gui_screenshot() {
        let dir = std::env::temp_dir().join("molnova_p6_01_unknown");
        let _ = std::fs::create_dir_all(&dir);
        let unknown_path = dir.join("mystery_payload.xyz_invalid_ext");
        std::fs::write(
            &unknown_path,
            "THIS IS NOT ANY KNOWN MOLECULAR FORMAT\n12345 ???\n",
        )
        .unwrap();

        let mut menu = FileMenuController::new();
        let cancel = AtomicBool::new(false);
        let res = menu.open_file_via_registry(&unknown_path, &cancel, &mut |_| {});
        match res {
            Err(ImportError::UnsupportedFormat { supported_list, .. }) => {
                assert!(supported_list.contains("PDB"));
                assert!(supported_list.contains("GRO"));
                assert!(supported_list.contains("XYZ"));
                assert!(supported_list.contains("MOL2"));
                assert!(supported_list.contains("MRC"));
            }
            other => panic!("Expected UnsupportedFormat with supported list, got {other:?}"),
        }
        assert!(menu.state.last_unsupported_message.is_some());

        // 渲染真实 egui FileMenu UI + 1280x720 GPU 复合截图
        let ui_ctx = egui::Context::default();
        let mut out = ui_ctx.run_ui(Default::default(), |ui| {
            menu.ui(ui);
        });
        out.textures_delta.clear();

        let xyz_path = dir.join("water_preview.txt");
        std::fs::write(
            &xyz_path,
            "3\nWater\nO  0.000  0.000  0.000\nH  0.757  0.586  0.000\nH -0.757  0.586  0.000\n",
        )
        .unwrap();
        let (_fmt, mol) = menu
            .open_file_via_registry(&xyz_path, &cancel, &mut |_| {})
            .expect("load preview water");

        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload scene");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.sync_camera_uniforms(&ctx.queue);

        let mut app = crate::MolNovaApp::new();
        app.camera = renderer.camera.clone();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );
        let render_egui = egui::Context::default();
        let out_path = std::env::temp_dir().join("molnova_p6_01_scene.png");
        let _tex = crate::render_composite_offscreen(
            &ctx,
            &mut renderer,
            &render_egui,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (1280, 720),
            1.0,
            Some(&out_path),
        )
        .expect("render P6-01 composite GPU screenshot");
        assert!(out_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
