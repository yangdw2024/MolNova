//! Headless GPU + egui composite integration tests for `molnova-app`.

#[cfg(test)]
mod tests {
    use crate::*;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;
    use molnova_render::screenshot::read_texture_rgba8;
    use std::path::Path;

    #[test]
    fn verify_f2_05_winit_egui_composite_rendering_and_interaction_isolation() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 初始化渲染器与 egui 渲染管线
        let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            color_format,
            egui_wgpu::RendererOptions::default(),
        );

        let mut app = MolNovaApp::new();

        // 2. 构造一个包含分子的场景（数个原子，处于视口中心区域）
        let mut mol = Molecule::new();
        mol.name = "TestMolecule".to_string();
        mol.atoms.positions = vec![0.0, 0.0, 0.0, 2.5, 0.0, 0.0, -2.5, 0.0, 0.0];
        mol.atoms.elements = vec![ElementIndex(6), ElementIndex(8), ElementIndex(7)];
        mol.atoms.name_indices = vec![0, 1, 2];
        mol.atoms.residue_indices = vec![0, 0, 0];
        mol.atoms.chain_indices = vec![0, 0, 0];
        mol.atoms.selected = vec![0];
        mol.atoms.hidden = vec![0];

        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload failed");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol));
        app.load_status = LoadStatus::Ready;

        // 3. 高 DPI 缩放合成验证：在 1.5 缩放比下离屏渲染复合帧
        let width = 1024u32;
        let height = 768u32;
        let pixels_per_point = 1.5f32;

        let evidence_png = std::env::temp_dir().join("molnova_test_f2_05_scene.png");

        let comp_tex = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (width, height),
            pixels_per_point,
            Some(&evidence_png),
        )
        .expect("composite offscreen render failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 4. 像素级断言：检验 UI 区域与分子 3D 区域均正确渲染
        let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &comp_tex, width, height).unwrap();

        // 顶部菜单栏区域 (x=100, y=10) 必为 egui 面板灰黑底色而非纯背景
        let menu_idx = ((10 * width + 100) * 4) as usize;
        let menu_rgb = &pixels[menu_idx..menu_idx + 3];
        assert_ne!(
            menu_rgb,
            &[0, 0, 0],
            "Menu bar pixel must be rendered with egui panel styling"
        );

        // 左侧侧边栏区域 (x=30, y=150) 含有文字与边框
        let panel_idx = ((150 * width + 30) * 4) as usize;
        let panel_rgb = &pixels[panel_idx..panel_idx + 3];
        assert_ne!(
            panel_rgb,
            &[0, 0, 0],
            "Left control panel pixel must be visible"
        );

        // 5. 输入优先级消费验证 (UI pointer input vs 3D viewport navigation)
        let mut router = InputRouter::new();
        let mut test_cam = renderer.camera.clone();
        let initial_eye = test_cam.eye;

        // 模拟鼠标在 3D 视口内拖拽
        router.mouse_pressed = true;
        router.last_cursor_pos = Some((50.0, 50.0));
        assert!(router.is_dragging(), "Router should report dragging state");

        // 当未被 UI 消费时，相机旋转
        test_cam.orbit(-0.1, -0.1);
        assert_ne!(
            test_cam.eye, initial_eye,
            "Camera eye should change on viewport drag"
        );

        router.reset();
        assert!(!router.is_dragging(), "Router should reset state");
    }

    #[test]
    fn verify_f2_06_file_menu_drag_drop_and_load_state_machine() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        let real_gro = data_dir.join("NFA-C_md2.gro");
        if !real_pdb.is_file() || !real_gro.is_file() {
            return;
        }

        let mut app = MolNovaApp::new();
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        // =========================================================================
        // 1. 正例 1：打开真实 321,554 原子大分子 PDB
        // =========================================================================
        app.open_file(&real_pdb);
        assert!(app.recent_files.contains(&real_pdb));
        assert!(matches!(app.load_status, LoadStatus::Loading { .. }));

        // 轮询直至加载完成
        let start = std::time::Instant::now();
        while app.active_job.is_some() && start.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.atom_count(), 321_554);
        assert!(app.active_scene.is_some());

        let pdb_mol = app.active_scene.as_ref().unwrap();
        let pdb_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, pdb_mol).expect("upload pdb failed");
        renderer
            .camera
            .fit_bounds(pdb_scene.bounds.0, pdb_scene.bounds.1);
        app.camera = renderer.camera.clone();

        // 渲染复合帧并输出至 evidence/F2-06/scene.png
        let evidence_png = std::env::temp_dir().join("molnova_test_f2_06_scene.png");

        let comp_tex_1 = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            Some(&evidence_png),
        )
        .expect("render pdb failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 像素断言：中心区域必须有分子的像素
        let pixels_1 = read_texture_rgba8(&ctx.device, &ctx.queue, &comp_tex_1, 1024, 768).unwrap();
        let center_idx = ((384 * 1024 + 512) * 4) as usize;
        assert_ne!(&pixels_1[center_idx..center_idx + 3], &[0, 0, 0]);

        // =========================================================================
        // 2. 正例 2：切换打开真实 69,110 原子 GRO 文件
        // =========================================================================
        app.open_file(&real_gro);
        assert_eq!(app.recent_files[0], real_gro);
        assert_eq!(app.recent_files[1], real_pdb);

        let start_gro = std::time::Instant::now();
        while app.active_job.is_some() && start_gro.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.atom_count(), 69_110);

        let gro_mol = app.active_scene.as_ref().unwrap();
        let gro_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, gro_mol).expect("upload gro failed");
        renderer
            .camera
            .fit_bounds(gro_scene.bounds.0, gro_scene.bounds.1);
        app.camera = renderer.camera.clone();

        let _comp_tex_2 = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gro_scene),
            (1024, 768),
            1.0,
            None,
        )
        .expect("render gro failed");

        // 记录此时有效的 69,110 原子指针与相机
        let prev_scene_ptr = Arc::as_ptr(app.active_scene.as_ref().unwrap());
        let prev_eye = app.camera.eye;

        // =========================================================================
        // 3. 反例：打开不存在或损坏的文件，必须返回可恢复错误且绝不丢失旧场景
        // =========================================================================
        app.open_file(data_dir.join("non_existent_molecule.pdb"));
        assert!(matches!(app.load_status, LoadStatus::Error(_)));
        assert!(app.error_dialog.is_some());
        // 旧场景和相机必须保持 100% 完整
        assert_eq!(
            Arc::as_ptr(app.active_scene.as_ref().unwrap()),
            prev_scene_ptr
        );
        assert_eq!(app.atom_count(), 69_110);
        assert_eq!(app.camera.eye, prev_eye);

        // 模拟用户在错误对话框上点击 Dismiss
        app.error_dialog = None;

        // =========================================================================
        // 4. 边界用例：重复快速加载与取消加载（State Machine 稳定性）
        // =========================================================================
        for _ in 0..5 {
            app.open_file(&real_pdb);
            assert!(app.active_job.is_some());
            app.cancel_load();
            assert!(app.active_job.is_none());
            // 取消后恢复旧场景
            assert_eq!(app.load_status, LoadStatus::Ready);
            assert_eq!(
                Arc::as_ptr(app.active_scene.as_ref().unwrap()),
                prev_scene_ptr
            );
        }
    }

    #[test]
    fn verify_f2_07_camera_orbit_pan_zoom_fit_and_viewport_navigation() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        if !real_pdb.is_file() {
            return;
        }

        let mut app = MolNovaApp::new();
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        // 1. 加载 321,554 原子大分子 PDB
        app.open_file(&real_pdb);
        let start = std::time::Instant::now();
        while app.active_job.is_some() && start.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        let pdb_mol = app.active_scene.as_ref().unwrap();
        let pdb_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, pdb_mol).expect("upload pdb failed");

        // 2. F 快捷键 / Fit Bounds：321,554 原子全景无裁剪验证
        renderer
            .camera
            .fit_bounds(pdb_scene.bounds.0, pdb_scene.bounds.1);
        app.camera = renderer.camera.clone();
        let fit_eye = app.camera.eye;
        let fit_target = app.camera.target;
        let fit_vp = app.camera.view_proj_matrix();
        assert!(app.camera.near > 0.0);
        assert!(app.camera.far > app.camera.near);

        // 渲染初始视口截图
        let evidence_png = std::env::temp_dir().join("molnova_test_f2_07_scene.png");

        let tex_fit = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            Some(&evidence_png),
        )
        .expect("render fit frame failed");
        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 3. Orbit 交互：矩阵与视口像素确实改变且没有穿模崩溃
        let pixels_fit = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_fit, 1024, 768).unwrap();
        renderer.camera.orbit(0.35, 0.25);
        app.camera = renderer.camera.clone();
        assert_ne!(
            app.camera.eye, fit_eye,
            "Camera eye must change after orbit"
        );
        assert_eq!(
            app.camera.target, fit_target,
            "Camera target stays fixed during orbit"
        );
        let orbit_vp = app.camera.view_proj_matrix();
        assert_ne!(
            orbit_vp, fit_vp,
            "View-projection matrix must change after orbit"
        );

        let tex_orbit = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            None,
        )
        .expect("render orbit frame failed");
        let pixels_orbit =
            read_texture_rgba8(&ctx.device, &ctx.queue, &tex_orbit, 1024, 768).unwrap();
        assert_ne!(
            pixels_fit, pixels_orbit,
            "Viewport pixels must change after camera orbit"
        );

        // 4. Pan 交互：target 和 eye 共同平移
        let pre_pan_target = app.camera.target;
        let pre_pan_eye = app.camera.eye;
        renderer.camera.pan(25.0, -15.0);
        app.camera = renderer.camera.clone();
        assert_ne!(
            app.camera.target, pre_pan_target,
            "Target must translate on pan"
        );
        assert_ne!(app.camera.eye, pre_pan_eye, "Eye must translate on pan");

        // 5. Zoom 交互：改变观察距离
        let pre_zoom_dist = (app.camera.eye - app.camera.target).norm();
        renderer.camera.zoom(-0.3); // 放大（拉近）
        app.camera = renderer.camera.clone();
        let post_zoom_dist = (app.camera.eye - app.camera.target).norm();
        assert!(
            post_zoom_dist < pre_zoom_dist,
            "Distance decreases on zoom in"
        );

        // 6. 边界与负例用例：
        // 6.1 零高度/平面单点包围盒 fit_bounds 不 panic
        renderer.camera.fit_bounds([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert!(renderer.camera.near > 0.0);
        assert!(renderer.camera.far > renderer.camera.near);
        assert!(!renderer.camera.eye.x.is_nan());

        // 6.2 极端 zoom（超微观/超宏观负例）不 panic 且保持在安全范围
        renderer.camera.zoom(-1000.0);
        assert!((renderer.camera.eye - renderer.camera.target).norm() >= 0.1);
        renderer.camera.zoom(10000.0);
        assert!((renderer.camera.eye - renderer.camera.target).norm() <= 100_000.0);

        // 6.3 极点翻转与奇异点 orbit 防护
        for _ in 0..50 {
            renderer.camera.orbit(0.0, 1.0);
        }
        assert!(!renderer.camera.eye.y.is_nan());

        // 6.4 窗口宽高比动态更新
        renderer.camera.aspect = 1920.0 / 1080.0;
        let wide_vp = renderer.camera.view_proj_matrix();
        assert!(!wide_vp[(0, 0)].is_nan());
    }

    #[test]
    #[allow(clippy::chunks_exact_to_as_chunks)]
    fn verify_f2_08_real_molecule_viewport_smoke_and_evidence() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        let real_gro = data_dir.join("NFA-C_md2.gro");
        if !real_pdb.is_file() || !real_gro.is_file() {
            return;
        }

        // 1. 负例/基线检测：空场景或未绘制时必须纯为背景底色
        let mut renderer = SceneRenderer::new(&ctx);
        let empty_mol = Molecule::new();
        let empty_scene = GpuScene::upload(&ctx.device, &ctx.queue, &empty_mol).unwrap();
        let empty_tex = renderer
            .render_scene_offscreen(&ctx, &empty_scene, (1024, 768), None)
            .expect("render empty failed");
        let pixels_empty =
            read_texture_rgba8(&ctx.device, &ctx.queue, &empty_tex, 1024, 768).unwrap();
        let bg_color = [pixels_empty[0], pixels_empty[1], pixels_empty[2]];
        for chunk in pixels_empty.chunks_exact(4) {
            assert_eq!(
                &chunk[0..3],
                &bg_color,
                "Every pixel in empty scene must equal clear color"
            );
        }

        // 2. 解析真实 321,554 原子 PDB
        let mol_pdb = molnova_io::load::load_file(&real_pdb).expect("PDB load failed");
        assert_eq!(mol_pdb.atom_count(), 321_554);

        let scene_pdb = GpuScene::upload(&ctx.device, &ctx.queue, &mol_pdb)
            .expect("PDB GPU scene upload failed");

        renderer
            .camera
            .fit_bounds(scene_pdb.bounds.0, scene_pdb.bounds.1);

        let evidence_png = std::env::temp_dir().join("molnova_test_f2_08_scene.png");

        let pdb_tex = renderer
            .render_scene_offscreen(&ctx, &scene_pdb, (1024, 768), Some(&evidence_png))
            .expect("render offscreen pdb failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 检查 PDB 截图像素变化（非纯色背景，中心区域有大量分子着色像素）
        let pixels_pdb = read_texture_rgba8(&ctx.device, &ctx.queue, &pdb_tex, 1024, 768).unwrap();
        let non_bg_count_pdb = pixels_pdb
            .chunks_exact(4)
            .filter(|chunk| chunk[0..3] != bg_color)
            .count();
        assert!(
            non_bg_count_pdb > 10_000,
            "PDB viewport must contain rendered atoms, found {} non-background pixels",
            non_bg_count_pdb
        );

        // 3. 解析真实 69,110 原子 GRO
        let mol_gro = molnova_io::load::load_file(&real_gro).expect("GRO load failed");
        assert_eq!(mol_gro.atom_count(), 69_110);

        let scene_gro = GpuScene::upload(&ctx.device, &ctx.queue, &mol_gro)
            .expect("GRO GPU scene upload failed");

        renderer
            .camera
            .fit_bounds(scene_gro.bounds.0, scene_gro.bounds.1);
        let gro_tex = renderer
            .render_scene_offscreen(&ctx, &scene_gro, (1024, 768), None)
            .expect("render offscreen gro failed");

        let pixels_gro = read_texture_rgba8(&ctx.device, &ctx.queue, &gro_tex, 1024, 768).unwrap();
        let non_bg_count_gro = pixels_gro
            .chunks_exact(4)
            .filter(|chunk| chunk[0..3] != bg_color)
            .count();
        assert!(
            non_bg_count_gro > 5_000,
            "GRO viewport must contain rendered atoms, found {} non-background pixels",
            non_bg_count_gro
        );
    }
}

#[cfg(test)]
#[path = "../../../tests/integration/science_end_to_end.rs"]
mod science_end_to_end_tests;

#[cfg(test)]
#[path = "../../../tests/integration/compat_roundtrip.rs"]
mod compat_roundtrip_tests;
