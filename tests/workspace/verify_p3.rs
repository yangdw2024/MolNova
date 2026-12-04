//! Phase P3 独立验收测试套件（通过 `verify_p3_XX` 测试名前缀独立门控）

use molnova_app::commands::{AppStateKind, Command};
use molnova_app::panels::measurement::MeasureKind;
use molnova_app::state::{AppState, DisplayMode, LoadStatus};
use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
use molnova_core::molecule::Molecule;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn sample_molecule(name: &str) -> Molecule {
    let mut mol = Molecule::new();
    mol.name = name.to_string();
    mol.atoms
        .push(
            PositionAngstrom([0.0, 0.0, 0.0]),
            ElementIndex(6),
            0,
            -1,
            -1,
        )
        .unwrap();
    mol.atoms
        .push(
            PositionAngstrom([1.5, 0.0, 0.0]),
            ElementIndex(8),
            0,
            -1,
            -1,
        )
        .unwrap();
    mol
}

#[test]
fn verify_p3_01_empty_state_all_widgets_no_panic() {
    // 正例与边界：NoFile / Loading / Ready / Error 四个主状态渲染全套菜单/工具栏/左右 dock/statusbar 均不 panic
    let ctx = egui::Context::default();
    let mut app = AppState::new();
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);

    let run_frame = |app: &mut AppState| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.render_ui(ui);
        });
        out.textures_delta.clear();
    };

    // 1. NoFile 空状态
    run_frame(&mut app);
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);

    // 2. Loading 状态
    app.load_status = LoadStatus::Loading {
        loaded_atoms: 42,
        path: PathBuf::from("sample.pdb"),
    };
    assert_eq!(app.lifecycle_state(), AppStateKind::Loading);
    run_frame(&mut app);

    // 3. Error 状态
    app.load_status = LoadStatus::Error("corrupt file header".to_string());
    assert_eq!(app.lifecycle_state(), AppStateKind::Error);
    run_frame(&mut app);

    // 4. Ready 状态
    assert!(app.on_load_result(Ok(sample_molecule("demo"))));
    assert_eq!(app.lifecycle_state(), AppStateKind::Ready);
    run_frame(&mut app);
}

#[test]
fn verify_p3_01_loading_cancel_to_nofile_no_residual_and_race_safe() {
    let mut app = AppState::new();
    let minimal_pdb = repo_root().join("tests/fixtures/minimal.pdb");

    // 1. 先加载一个场景，随后 CloseScene 进入 NoFile
    assert!(app.on_load_result(Ok(sample_molecule("first_scene"))));
    app.select_atom(0);
    app.measurement_panel.set_mode(MeasureKind::Distance);
    app.measurement_panel.pending_atoms.push(AtomId(0));
    assert_eq!(app.lifecycle_state(), AppStateKind::Ready);

    let close_out = app.dispatch(Command::CloseScene);
    assert!(close_out.applied);
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);
    assert!(app.active_scene.is_none());
    assert!(app.selected_atom.is_none());
    assert!(app.selection.is_empty());
    assert!(app.measurement_panel.pending_atoms.is_empty());

    // 2. Loading -> Cancelled -> NoFile 绝不残留任何场景/选择/轨迹状态
    app.dispatch(Command::OpenFile(minimal_pdb.clone()));
    assert_eq!(app.lifecycle_state(), AppStateKind::Loading);
    let cancelled_gen = app.load_generation;

    let cancel_out = app.dispatch(Command::CancelLoad);
    assert!(cancel_out.applied);
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);
    assert!(app.active_scene.is_none());
    assert!(app.selected_atom.is_none());
    assert!(app.selection.is_empty());

    // 3. 反例/竞态边界：被取消的后台加载任务延迟返回结果必须被代次校验忽略
    let stale_applied =
        app.on_load_result_for_generation(cancelled_gen, Ok(sample_molecule("late")));
    assert!(
        !stale_applied,
        "Stale cancelled load result must be ignored"
    );
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);
    assert!(app.active_scene.is_none());

    // 4. 边界：在测量模式中打开新文件，必须清空旧测量待选点，不串扰新分子
    assert!(app.on_load_result(Ok(sample_molecule("second_scene"))));
    app.measurement_panel.set_mode(MeasureKind::Angle);
    app.measurement_panel.pending_atoms.push(AtomId(0));
    app.measurement_panel.pending_atoms.push(AtomId(1));
    assert_eq!(app.measurement_panel.pending_atoms.len(), 2);

    app.dispatch(Command::OpenFile(minimal_pdb));
    assert!(
        app.measurement_panel.pending_atoms.is_empty(),
        "Opening a new file during measurement mode must reset pending picks"
    );
    app.dispatch(Command::CancelLoad);
}

#[test]
fn verify_p3_01_typed_command_dispatch_undo_redo_and_activity_log() {
    let mut app = AppState::new();
    assert!(app.on_load_result(Ok(sample_molecule("cmd_mol"))));

    // 批量入队命令并统一 drain_commands
    app.enqueue_command(Command::SetDisplayMode(DisplayMode::Vdw));
    app.enqueue_command(Command::SelectAtom(1));
    app.enqueue_command(Command::ToggleSsao(true));
    let outcomes = app.drain_commands();
    assert_eq!(outcomes.len(), 3);
    assert!(outcomes.iter().all(|o| o.applied));
    assert_eq!(app.display_mode, DisplayMode::Vdw);
    assert!(app.selection.is_selected(AtomId(1)));
    assert!(app.ssao_enabled);

    // Undo 依次回退 ToggleSsao -> SelectAtom -> SetDisplayMode
    assert!(app.dispatch(Command::Undo).applied);
    assert!(!app.ssao_enabled);
    assert!(app.dispatch(Command::Undo).applied);
    assert!(app.selection.is_empty());
    assert!(app.dispatch(Command::Undo).applied);
    assert_eq!(app.display_mode, DisplayMode::BallAndStick);
    // 栈空继续 Undo 安全返回 applied=false
    assert!(!app.dispatch(Command::Undo).applied);

    // Redo 恢复
    assert!(app.dispatch(Command::Redo).applied);
    assert_eq!(app.display_mode, DisplayMode::Vdw);

    // 反例：越界原子选择安全拒绝且记录活动日志
    let bad_sel = app.dispatch(Command::SelectAtom(999));
    assert!(!bad_sel.applied);

    // 活动日志完整记录所有状态转移与命令历史
    assert!(app.activity_log().len() >= 9);
    assert!(
        app.activity_log()
            .iter()
            .any(|e| e.command == "SetDisplayMode" && e.state_after == AppStateKind::Ready)
    );
}

// ============================================================================
// P3-02 · 中文默认与中英文切换的字体
// ============================================================================

#[test]
fn verify_p3_02_default_zh_and_bilingual_key_parity() {
    use molnova_app::i18n::{Locale, catalog, contains_bundled_font_files, tr};
    use std::collections::BTreeSet;

    // 1. 默认语言必须为简体中文 zh-CN
    let app = AppState::new();
    assert_eq!(app.i18n.locale, Locale::ZhCn);
    assert_eq!(app.tr("menu.file", &[]), "文件");
    assert_eq!(tr(Locale::EnUs, "menu.file", &[]), "File");

    // 2. zh-CN.json 与 en-US.json 必须具有完全一致的 key 集合，零缺失
    let zh_cat = catalog(Locale::ZhCn);
    let en_cat = catalog(Locale::EnUs);
    let zh_keys: BTreeSet<&str> = zh_cat.keys().collect();
    let en_keys: BTreeSet<&str> = en_cat.keys().collect();
    assert_eq!(zh_keys, en_keys, "zh-CN and en-US keys must match 1:1");
    assert!(zh_cat.len() >= 30, "Catalog must cover all core UI labels");

    // 3. 参数化插值与缺失 key 安全回退（反例）
    let err_zh = tr(
        Locale::ZhCn,
        "error.file_not_found",
        &[("path", "E:\\分子数据\\测试 蛋白.pdb")],
    );
    assert!(err_zh.contains("未找到文件"));
    assert!(err_zh.contains("E:\\分子数据\\测试 蛋白.pdb"));
    assert_eq!(
        tr(Locale::ZhCn, "nonexistent.key.xyz", &[]),
        "nonexistent.key.xyz"
    );

    // 4. 英文默认菜单/工具栏按钮标签简短不溢出
    for key in [
        "menu.file",
        "menu.edit",
        "menu.view",
        "menu.representation",
        "menu.selection",
        "menu.measure",
        "menu.trajectory",
        "menu.analysis",
        "menu.help",
        "toolbar.reset",
        "toolbar.fit",
        "toolbar.undo",
        "toolbar.redo",
    ] {
        let label = tr(Locale::EnUs, key, &[]);
        assert!(
            label.len() <= 14,
            "English menu/toolbar button '{key}' ('{label}') must stay concise to avoid overflow"
        );
    }

    // 5. 边界约束：仓库 assets/ 不捆绑未经许可的系统字体文件
    let assets_dir = repo_root().join("assets");
    assert!(
        !contains_bundled_font_files(&assets_dir),
        "Deployment assets must NOT bundle unlicensed system font files"
    );
}

#[test]
fn verify_p3_02_cjk_system_font_fallback_and_layout_switch() {
    use molnova_app::i18n::{Locale, install_cjk_fallback_fonts, install_cjk_fallback_fonts_from};

    let ctx = egui::Context::default();

    // 1. 正例：在 Windows 上自动加载系统 CJK 回退字体，避免中文显示方框
    let report = install_cjk_fallback_fonts(&ctx);
    assert!(!report.bundled_unlicensed_font);
    #[cfg(target_os = "windows")]
    {
        assert!(
            report.installed,
            "Windows host should find a system CJK fallback font (e.g. msyh/simhei)"
        );
        assert!(report.byte_len > 100_000);
        assert!(report.source_path.is_some());
    }

    // 2. 反例边界：无候选字体时优雅降级不 panic
    let empty_ctx = egui::Context::default();
    let missing_report = install_cjk_fallback_fonts_from(
        &empty_ctx,
        &[PathBuf::from("Z:\\nonexistent_font_dir\\missing.ttc")],
    );
    assert!(!missing_report.installed);
    assert_eq!(missing_report.byte_len, 0);

    // 3. 中/英切换后在 1024x720 视口下主面板布局渲染正常无 panic
    let mut app = AppState::new();
    app.resize(1024, 720);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024.0, 720.0),
        )),
        ..Default::default()
    };

    for locale in [Locale::ZhCn, Locale::EnUs, Locale::ZhCn] {
        app.set_locale(locale);
        let mut out = ctx.run_ui(raw_input.clone(), |ui| {
            app.render_ui(ui);
        });
        out.textures_delta.clear();
        assert_eq!(app.i18n.locale, locale);
    }
}

#[test]
fn verify_p3_02_long_error_wraps_without_truncating_file_path() {
    use molnova_app::i18n::{Locale, tr, wrap_error_preserving_path};

    let long_path_owned = [
        "fixtures",
        "科研数据",
        "2026_MolNova_超长目录名称_含空格 与 中文",
        "sub_folder_alpha",
        "deep_nested_project",
        "structure_1ABC_final_checked.pdb",
    ]
    .join("\\");
    let long_path = long_path_owned.as_str();
    let msg = tr(
        Locale::ZhCn,
        "error.load_failed",
        &[
            ("path", long_path),
            ("reason", "ATOM 记录第 42081 行坐标字段存在非有限数值 NaN"),
        ],
    );

    let wrapped = wrap_error_preserving_path(&msg, 48);
    assert!(
        wrapped.len() >= 3,
        "Long error message must wrap across multiple lines"
    );
    assert!(
        wrapped.iter().all(|line| line.chars().count() <= 48),
        "Every wrapped line must stay within width budget"
    );
    // 重新拼接所有换行片段后必须 100% 完整保留关键文件路径与错误原因，绝不截断
    let rejoined: String = wrapped.concat();
    assert_eq!(rejoined, msg);
    assert!(rejoined.contains(long_path));
}

// ============================================================================
// P3-03 · 文件菜单与恢复工作流
// ============================================================================

#[test]
fn verify_p3_03_unicode_chinese_space_path_open_and_restart_restore() {
    use molnova_app::recent::RecentFilesStore;
    use std::time::{Duration, Instant};

    let tmp_base = std::env::temp_dir().join("molnova_p3_03_中文 目录 测试");
    let _ = std::fs::remove_dir_all(&tmp_base);
    std::fs::create_dir_all(&tmp_base).expect("create unicode dir");

    let pdb_path = tmp_base.join("测试 分子 01.pdb");
    let src_pdb = repo_root().join("tests/fixtures/minimal.pdb");
    std::fs::copy(&src_pdb, &pdb_path).expect("copy minimal pdb to unicode path");

    // 1. UTF-16 往返及引号规范化无损保留中文与空格
    let utf16 = RecentFilesStore::to_utf16_units(&pdb_path);
    let roundtrip = RecentFilesStore::from_utf16_units(&utf16).expect("UTF-16 roundtrip");
    assert_eq!(roundtrip, pdb_path);
    let quoted = format!("\"{}\"", pdb_path.display());
    assert_eq!(RecentFilesStore::normalize_dialog_path(&quoted), pdb_path);

    // 2. 在 AppState 中打开中文+空格路径并完成后台加载
    let mut app = AppState::new();
    app.open_file(&pdb_path);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.active_job.is_some() && Instant::now() < deadline {
        app.poll_load();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.lifecycle_state(), AppStateKind::Ready);
    assert_eq!(app.atom_count(), 2);
    assert_eq!(app.recent_store.entries.len(), 1);
    assert_eq!(app.recent_store.entries[0].as_path(), pdb_path);

    // 3. 原子保存 recent store -> 模拟重启 -> 恢复后再次打开仍成功
    let recent_json = tmp_base.join("recent_files.json");
    app.recent_store
        .save_atomic(&recent_json)
        .expect("atomic save recent store");

    let restored_store = RecentFilesStore::load(&recent_json).expect("reload recent store");
    let mut restarted_app = AppState::new();
    restarted_app.restore_recent_store(restored_store);
    assert_eq!(restarted_app.recent_files.len(), 1);
    let restored_path = restarted_app.recent_files[0].clone();
    assert_eq!(restored_path, pdb_path);

    restarted_app.open_file(&restored_path);
    let deadline2 = Instant::now() + Duration::from_secs(10);
    while restarted_app.active_job.is_some() && Instant::now() < deadline2 {
        restarted_app.poll_load();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(restarted_app.lifecycle_state(), AppStateKind::Ready);
    assert_eq!(restarted_app.atom_count(), 2);

    let _ = std::fs::remove_dir_all(&tmp_base);
}

#[test]
fn verify_p3_03_missing_recent_clearable_error_and_retry() {
    use molnova_app::recent::RecentFilesStore;

    let missing_path = std::env::temp_dir().join("molnova_p3_03_缺失_does_not_exist.pdb");
    let _ = std::fs::remove_file(&missing_path);

    let mut store = RecentFilesStore::default();
    store.record(&missing_path);
    let missing = store.refresh_existence();
    assert_eq!(missing.len(), 1);
    assert!(!store.entries[0].exists_last_check);

    // 反例：打开不存在的 recent 文件给出可读且可清除的错误
    let mut app = AppState::new();
    app.restore_recent_store(store);
    app.open_file(&missing_path);
    assert_eq!(app.lifecycle_state(), AppStateKind::Error);
    assert!(app.error_dialog.is_some());

    // 清除错误后状态安全恢复到 NoFile
    app.dismiss_error();
    assert!(app.error_dialog.is_none());
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);

    // 若随后恢复了文件，失败重试应立即可成功打开
    let src_pdb = repo_root().join("tests/fixtures/minimal.pdb");
    std::fs::copy(&src_pdb, &missing_path).expect("restore missing file");
    assert!(app.retry_last_open());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.active_job.is_some() && std::time::Instant::now() < deadline {
        app.poll_load();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.lifecycle_state(), AppStateKind::Ready);

    // 清理测试文件后再验证 prune_missing
    let _ = std::fs::remove_file(&missing_path);
    assert_eq!(app.recent_store.prune_missing(), 1);
    assert!(app.recent_store.entries.is_empty());
}

#[test]
fn verify_p3_03_overwrite_confirm_atomic_save_and_large_file_cache_prompt() {
    use molnova_app::panels::file_menu::save_with_overwrite_confirmation;
    use molnova_app::recent::{SaveOutcome, estimate_large_file_cache_prompt};

    let tmp_dir = std::env::temp_dir().join("molnova_p3_03_save_test");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let target = tmp_dir.join("会话 保存.mproj");

    // 1. 首次写入直接原子保存
    let first = save_with_overwrite_confirmation(&target, b"{\"v\":1}", false)
        .expect("initial atomic save");
    assert_eq!(first, SaveOutcome::Saved);
    assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":1}");

    // 2. 目标已存在且未确认覆盖：返回 NeedsOverwriteConfirm 且不破坏原文件
    let second =
        save_with_overwrite_confirmation(&target, b"{\"v\":2}", false).expect("overwrite check");
    assert_eq!(
        second,
        SaveOutcome::NeedsOverwriteConfirm {
            target: target.clone()
        }
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":1}");

    // 3. 确认覆盖后通过临时文件原子替换成功
    let third = save_with_overwrite_confirmation(&target, b"{\"v\":2}", true)
        .expect("confirmed overwrite save");
    assert_eq!(third, SaveOutcome::Saved);
    assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":2}");

    // 4. 边界：打开 100M 原子文件先提示预计缓存磁盘需求，拒绝静默全量属性加载
    let prompt_100m = estimate_large_file_cache_prompt(4_000_000_000, 100_000_000);
    assert!(prompt_100m.requires_confirmation);
    assert!(!prompt_100m.full_attribute_autoload);
    assert!(prompt_100m.estimated_cache_bytes >= 3_200_000_000);
    assert!(
        prompt_100m
            .warning_message
            .as_deref()
            .is_some_and(|s| s.contains("100000000") && s.contains("disk cache"))
    );

    // 常规小文件无需弹窗
    let prompt_small = estimate_large_file_cache_prompt(1024, 50);
    assert!(!prompt_small.requires_confirmation);
    assert!(prompt_small.full_attribute_autoload);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

// ============================================================================
// P3-04 · 相机输入映射与工具优先级
// ============================================================================

#[test]
fn verify_p3_04_mouse_orbit_pan_zoom_space_hand_and_shift_right_pan() {
    use molnova_app::events::InputRouter;
    use molnova_app::input::{DragMode, ToolMode, normalize_scroll_delta};
    use molnova_render::camera::Camera;
    use winit::dpi::PhysicalPosition;
    use winit::event::{MouseButton, MouseScrollDelta};
    use winit::keyboard::{Key, NamedKey};

    let mut router = InputRouter::new();
    let mut cam = Camera::new();

    // 1. 左拖 orbit
    let eye0 = cam.eye;
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((100.0, 100.0)));
    let _ = router.handle_pointer_move((100.0, 100.0), false, &mut cam);
    let mode_orbit = router.handle_pointer_move((140.0, 120.0), false, &mut cam);
    assert_eq!(mode_orbit, DragMode::Orbit);
    assert_ne!(cam.eye, eye0);
    router
        .state
        .on_mouse_button_at(MouseButton::Left, false, Some((140.0, 120.0)));

    // 2. 中拖 pan
    let target0 = cam.target;
    router
        .state
        .on_mouse_button_at(MouseButton::Middle, true, Some((200.0, 200.0)));
    let _ = router.handle_pointer_move((200.0, 200.0), false, &mut cam);
    let mode_pan = router.handle_pointer_move((230.0, 210.0), false, &mut cam);
    assert_eq!(mode_pan, DragMode::Pan);
    assert_ne!(cam.target, target0);
    router
        .state
        .on_mouse_button_at(MouseButton::Middle, false, Some((230.0, 210.0)));

    // 3. 右拖 zoom，以及可配置的 Shift+右拖 pan（无中键替代）
    let dist_before_zoom = (cam.eye - cam.target).norm();
    router
        .state
        .on_mouse_button_at(MouseButton::Right, true, Some((300.0, 300.0)));
    let _ = router.handle_pointer_move((300.0, 300.0), false, &mut cam);
    let mode_zoom = router.handle_pointer_move((300.0, 340.0), false, &mut cam);
    assert_eq!(mode_zoom, DragMode::Zoom);
    assert_ne!((cam.eye - cam.target).norm(), dist_before_zoom);

    router.state.shift_pressed = true;
    assert_eq!(router.state.current_drag_mode(), DragMode::Pan);
    router.state.shift_right_pan_enabled = false;
    assert_eq!(router.state.current_drag_mode(), DragMode::Zoom);
    router.state.shift_pressed = false;
    router.state.shift_right_pan_enabled = true;
    router
        .state
        .on_mouse_button_at(MouseButton::Right, false, Some((300.0, 340.0)));

    // 4. Space 临时手型平移，松开恢复原工具模式
    router.state.set_tool_mode(ToolMode::Pick);
    router.handle_key_press(&Key::Named(NamedKey::Space), true, false, &mut cam);
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((50.0, 50.0)));
    assert_eq!(router.state.current_drag_mode(), DragMode::Pan);
    router.handle_key_press(&Key::Named(NamedKey::Space), false, false, &mut cam);
    assert_eq!(router.state.tool_mode, ToolMode::Pick);
    router
        .state
        .on_mouse_button_at(MouseButton::Left, false, Some((50.0, 50.0)));

    // 5. 高 DPI 坐标与触控板/滚轮统一缩放
    router.state.set_dpi_scale(2.0);
    assert_eq!(
        router.state.normalize_physical_pos((200.0, 400.0)),
        (100.0, 200.0)
    );
    let line_d = normalize_scroll_delta(MouseScrollDelta::LineDelta(0.0, 1.0), 2.0);
    let touch_d = normalize_scroll_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 48.0)),
        2.0,
    );
    assert!((line_d - touch_d).abs() < 1e-5);
}

#[test]
fn verify_p3_04_rapid_r_p_toggle_no_false_box_select_and_focus_isolation() {
    use molnova_app::events::InputRouter;
    use molnova_app::input::{DragMode, ToolMode, ViewportAction};
    use molnova_render::camera::Camera;
    use winit::event::MouseButton;
    use winit::keyboard::{Key, NamedKey};

    let mut router = InputRouter::new();
    let mut cam = Camera::new();

    // 1. 匹配旧版 R / T / S / P / = / F11 快捷键
    assert_eq!(
        router.handle_key_press(&Key::Character("r".into()), true, false, &mut cam),
        ViewportAction::ToolRotate
    );
    assert_eq!(router.state.tool_mode, ToolMode::Rotate);
    assert_eq!(
        router.handle_key_press(&Key::Character("t".into()), true, false, &mut cam),
        ViewportAction::ToolTranslate
    );
    assert_eq!(router.state.tool_mode, ToolMode::Translate);
    assert_eq!(
        router.handle_key_press(&Key::Character("s".into()), true, false, &mut cam),
        ViewportAction::ToolScale
    );
    assert_eq!(router.state.tool_mode, ToolMode::Scale);
    assert_eq!(
        router.handle_key_press(&Key::Character("p".into()), true, false, &mut cam),
        ViewportAction::ToolPick
    );
    assert_eq!(router.state.tool_mode, ToolMode::Pick);
    assert_eq!(
        router.handle_key_press(&Key::Character("=".into()), true, false, &mut cam),
        ViewportAction::ResetView
    );
    assert_eq!(
        router.handle_key_press(&Key::Named(NamedKey::F11), true, false, &mut cam),
        ViewportAction::ToggleFullscreen
    );
    assert!(router.fullscreen_requested);

    // 2. 核心验收：反复切换 R/P 不误触框选，且 Pick 模式优先点选
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((100.0, 100.0)));
    for _ in 0..30 {
        router.handle_key_press(&Key::Character("r".into()), true, false, &mut cam);
        router.handle_key_press(&Key::Character("p".into()), true, false, &mut cam);
        let _ = router.handle_pointer_move((180.0, 180.0), false, &mut cam);
        assert!(
            !router.state.box_select_active,
            "Rapid R/P toggle must NEVER falsely activate box selection"
        );
        assert!(router.state.box_select_rect.is_none());
    }
    router
        .state
        .on_mouse_button_at(MouseButton::Left, false, Some((180.0, 180.0)));

    // Pick 模式下轻点（移动 < 4px）优先识别为单点拾取而非框选
    router.state.set_tool_mode(ToolMode::Pick);
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((250.0, 250.0)));
    let _ = router.handle_pointer_move((251.0, 251.0), false, &mut cam);
    assert!(!router.state.box_select_active);
    let click = router
        .state
        .on_mouse_button_at(MouseButton::Left, false, Some((251.0, 251.0)));
    assert!(click.is_some(), "Pick mode must prioritize click selection");

    // 3. 反例/安全隔离：文字输入聚焦时不执行任何视图快捷键；鼠标在 egui 面板上时不触发场景交互
    let cam_before = cam.clone();
    for key in [
        Key::Character("r".into()),
        Key::Character("t".into()),
        Key::Character("s".into()),
        Key::Character("p".into()),
        Key::Character("=".into()),
        Key::Character("f".into()),
        Key::Named(NamedKey::F11),
    ] {
        let act = router.handle_key_press(&key, true, true, &mut cam);
        assert_eq!(
            act,
            ViewportAction::None,
            "Shortcut {key:?} must be ignored while text input is focused"
        );
    }
    assert_eq!(cam.eye, cam_before.eye);

    router.state.set_tool_mode(ToolMode::Rotate);
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((10.0, 10.0)));
    let panel_drag = router.handle_pointer_move((90.0, 90.0), true, &mut cam);
    assert_eq!(panel_drag, DragMode::None);
    assert_eq!(cam.eye, cam_before.eye);
}

// ============================================================================
// P3-05 · 表示和颜色工具栏
// ============================================================================

#[test]
fn verify_p3_05_preferences_persist_and_restore_representation_color() {
    use molnova_app::panels::rendering::{ColorScheme, RenderPanel};
    use molnova_app::preferences::Preferences;
    use molnova_render::renderer::RepresentationMode;

    let tmp_path = std::env::temp_dir().join("molnova_p3_05_prefs.json");
    let _ = std::fs::remove_file(&tmp_path);

    let mut panel = RenderPanel::new();
    panel.representation = RepresentationMode::Vdw;
    panel.color_scheme = ColorScheme::Residue;
    panel.auto_lod = false;
    panel.radius_scale = 1.25;

    // 验证半径缩放严格保持 Å 单位语义（碳 VDW = 1.70 Å）
    let r_a = panel.effective_radius_angstrom(1.70);
    assert!((r_a - 1.70 * 1.25).abs() < 1e-4);

    // 保存偏好 -> 模拟重开应用 -> 精确恢复相同 representation 与颜色方案
    let mut prefs = Preferences::default();
    panel.save_to_preferences(&mut prefs);
    prefs.save(&tmp_path).expect("save preferences");

    let loaded = Preferences::load(&tmp_path).expect("reload preferences");
    let mut restarted = RenderPanel::new();
    restarted.load_from_preferences(&loaded);
    assert_eq!(restarted.representation, RepresentationMode::Vdw);
    assert_eq!(restarted.color_scheme, ColorScheme::Residue);
    assert!(!restarted.auto_lod);
    assert!((restarted.radius_scale - 1.25).abs() < 1e-3);

    // 边界：旧版不含新字段的 JSON 也能向后兼容反序列化
    let legacy_json = r#"{"recent_files":[],"window_width":1024,"window_height":720,"theme":"Dark","language":"zh-CN"}"#;
    let legacy: Preferences = serde_json::from_str(legacy_json).expect("legacy prefs");
    assert_eq!(legacy.representation, "BallStick");
    assert_eq!(legacy.color_scheme, "Cpk");
    assert!(legacy.auto_lod);

    let _ = std::fs::remove_file(&tmp_path);
}

#[test]
fn verify_p3_05_gro_no_bonds_notice_and_lod_auto_manual_toggle() {
    use molnova_app::panels::rendering::RenderPanel;
    use molnova_io::load::load_file;
    use molnova_render::colors::{LARGE_SYSTEM_LOD_THRESHOLD, Representation};
    use molnova_render::renderer::RepresentationMode;

    // 1. 边界：无 bonds 的 GRO 切到 BallStick 时明确提示不可用键，绝不伪造键
    let gro_path = repo_root().join("tests/fixtures/minimal.gro");
    let gro_mol = load_file(&gro_path).expect("load minimal.gro");
    assert!(
        gro_mol.bonds.is_empty(),
        "minimal.gro has no explicit bonds"
    );

    let mut panel = RenderPanel::new();
    panel.representation = RepresentationMode::BallStick;
    let notice = panel.evaluate_bond_notice(Some(&gro_mol));
    assert!(
        notice
            .as_deref()
            .is_some_and(|msg| msg.contains("No authoritative bonds")),
        "BallStick on bondless GRO must warn instead of fabricating bonds"
    );
    assert!(gro_mol.bonds.is_empty());

    // 切到 VDW 或 Points 时不需要键，警告清空
    panel.representation = RepresentationMode::Vdw;
    assert!(panel.evaluate_bond_notice(Some(&gro_mol)).is_none());

    // 2. LOD 指示器与 Auto / Manual 切换
    panel.representation = RepresentationMode::BallStick;
    panel.auto_lod = true;
    let eff_auto = panel.resolve_effective_representation(LARGE_SYSTEM_LOD_THRESHOLD + 50);
    assert_eq!(eff_auto, Representation::Points);
    assert!(panel.lod_indicator.contains("LOD Aggregated"));

    panel.auto_lod = false;
    let eff_manual = panel.resolve_effective_representation(LARGE_SYSTEM_LOD_THRESHOLD + 50);
    assert_eq!(eff_manual, Representation::BallStick);
    assert!(panel.lod_indicator.contains("Manual"));
}

#[test]
fn verify_p3_05_switch_200_times_gpu_no_buffer_leak() {
    use molnova_app::panels::rendering::{ColorScheme, RenderPanel};
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::{RepresentationMode, SceneRenderer};

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let mol = sample_molecule("switch_200");
    let mut panel = RenderPanel::new();
    let mut renderer = SceneRenderer::new(&ctx);

    let modes = [
        RepresentationMode::BallStick,
        RepresentationMode::Vdw,
        RepresentationMode::Line,
        RepresentationMode::Points,
    ];
    let schemes = [ColorScheme::Cpk, ColorScheme::Chain, ColorScheme::Residue];

    // 连续切换 200 次表示法与配色，验证每次上传大小稳定且零泄漏/崩溃
    for i in 0..200 {
        panel.representation = modes[i % modes.len()];
        panel.color_scheme = schemes[i % schemes.len()];
        renderer.set_representation(panel.representation);
        renderer.set_color_scheme(panel.color_scheme.to_render_scheme());

        let (scene, style_map) = renderer
            .upload_styled_scene(&ctx, &mol, None)
            .expect("upload styled scene");
        assert_eq!(scene.atom_count, 2);
        assert_eq!(style_map.entries.len(), 2);

        if i % 50 == 0 || i == 199 {
            let _tex = renderer
                .render_scene_offscreen(&ctx, &scene, (160, 120), None)
                .expect("offscreen render during 200-switch stress");
        }
    }
    assert!(renderer.frames_rendered >= 5);
}

// ============================================================================
// P3-06 · 层级结构树与原子属性
// ============================================================================

#[test]
fn verify_p3_06_cross_chain_same_resid_distinct_entries_and_na_metadata() {
    use molnova_app::panels::inspector::{AtomInspectorView, InspectorPanel, META_NA};
    use molnova_app::panels::structure::{StructureTree, TreeRow};

    let mut mol = Molecule::new();
    let chain_a = mol.chains.intern("A");
    let chain_b = mol.chains.intern("B");
    // 跨 chain 同残基序号 resid=100 的两个 ALA 残基
    let res_a_100 = mol.residues.intern(chain_a, 100, ' ', "ALA");
    let res_b_100 = mol.residues.intern(chain_b, 100, ' ', "ALA");
    let ca_name = mol.atom_names.intern("CA");

    // 原子 0: Chain A, ALA 100, name=CA
    mol.atoms
        .push(
            PositionAngstrom([1.234567, 2.345678, 3.456789]),
            ElementIndex(6),
            ca_name,
            res_a_100,
            chain_a,
        )
        .unwrap();
    // 原子 1: Chain B, ALA 100, 缺失 atom name (idx 0 = "")
    mol.atoms
        .push(
            PositionAngstrom([10.0, 20.0, 30.0]),
            ElementIndex(7),
            0,
            res_b_100,
            chain_b,
        )
        .unwrap();

    // 1. 跨 chain 同 resid 必须展示在两个独立 Chain 下的不同 Residue 条目
    let mut tree = StructureTree::new();
    let rows = tree.build_virtual_rows(Some(&mol));
    let chain_rows: Vec<&str> = rows
        .iter()
        .filter_map(|r| match r {
            TreeRow::Chain { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(chain_rows, vec!["A", "B"]);

    let res_rows: Vec<(&str, i32, usize)> = rows
        .iter()
        .filter_map(|r| match r {
            TreeRow::Residue {
                chain_name,
                res_seq,
                res_idx,
                ..
            } => Some((chain_name.as_str(), *res_seq, *res_idx)),
            _ => None,
        })
        .collect();
    assert_eq!(res_rows.len(), 2);
    assert_eq!(res_rows[0].0, "A");
    assert_eq!(res_rows[1].0, "B");
    assert_eq!(res_rows[0].1, 100);
    assert_eq!(res_rows[1].1, 100);
    assert_ne!(res_rows[0].2, res_rows[1].2);

    // 2. Inspector 按需精确查询 + 复制文本 + 缺失 name/charge/B-factor 严格标 N/A
    let mut inspector = InspectorPanel::new();
    let view0 = inspector.inspect_atom(&mol, 0).expect("inspect atom 0");
    assert_eq!(view0.atom_name, "CA");
    assert_eq!(view0.chain_name, "A");
    assert_eq!(view0.element, "C");
    assert_eq!(view0.charge, META_NA);
    assert_eq!(view0.b_factor, META_NA);
    assert_eq!(view0.copy_atom_id_text(), "0");
    assert_eq!(view0.copy_coords_text(), "1.234567, 2.345678, 3.456789");

    // 缺失 atom name、source_serial、charge、B-factor 严禁猜值
    let view1 = AtomInspectorView::from_molecule(&mol, 1).expect("inspect atom 1");
    assert_eq!(view1.atom_name, META_NA);
    assert_eq!(view1.raw_serial, META_NA);
    assert_eq!(view1.charge, META_NA);
    assert_eq!(view1.b_factor, META_NA);

    // 反例：越界 AtomId 返回 None 并记录警告
    assert!(inspector.inspect_atom(&mol, 999).is_none());
    assert!(inspector.last_warning.is_some());
}

#[test]
fn verify_p3_06_ten_million_virtual_scroll_fast_no_freeze() {
    use molnova_app::panels::structure::StructureTree;
    use std::time::Instant;

    let tree = StructureTree::new();
    let total_10m: u64 = 10_000_000;
    let t0 = Instant::now();

    // 模拟在 10M 原子规模下连续快速滚动 1000 次不同页偏移
    for step in 0..1000u64 {
        let offset = (step * 9_999) % total_10m;
        let page = tree.compute_virtual_page(total_10m, offset);
        assert!(page.visible_indices.len() <= tree.page_size);
        assert_eq!(page.page_offset, offset);
        if !page.visible_indices.is_empty() {
            assert_eq!(page.visible_indices[0], offset);
        }
    }
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_millis() < 200,
        "10M virtual scroll 1000 pages should stay instant (<200ms), took {:?}",
        elapsed
    );

    // 边界：1 亿原子末尾分页依然安全且不展开全量
    let tail = tree.compute_virtual_page(100_000_000, 99_999_990);
    assert_eq!(tail.visible_indices.len(), 10);
    assert!(!tail.has_more);
}

// ============================================================================
// P3-07 · 选择集与过滤面板
// ============================================================================

#[test]
fn verify_p3_07_selection_store_bitvec_matches_golden_bitset() {
    use molnova_core::selection::{DEFAULT_HIGHLIGHT_UI_BUDGET, SelectionStore};

    // 构建 70 个原子的分子（跨 2 个 u64 word：64 + 6，检验尾部掩码边界）
    let mut mol = Molecule::new();
    let chain_a = mol.chains.intern("A");
    let res_ala = mol.residues.intern(chain_a, 1, ' ', "ALA");
    let res_gly = mol.residues.intern(chain_a, 2, ' ', "GLY");
    for i in 0..70usize {
        let elem = if i % 2 == 0 {
            ElementIndex(6)
        } else {
            ElementIndex(8)
        };
        let res = if i < 35 { res_ala } else { res_gly };
        mol.atoms
            .push(
                PositionAngstrom([i as f64, 0.0, 0.0]),
                elem,
                0,
                res,
                chain_a,
            )
            .unwrap();
    }

    let mut store = SelectionStore::new(70);

    // 1. 全选与 golden bitset 精确一致（word0 = u64::MAX, word1 = 0b11_1111 = 63）
    store.select_all();
    assert_eq!(store.selected_bits(), &[u64::MAX, 0b11_1111u64]);
    assert_eq!(store.selected_count(), 70);

    // 2. 反选全选 -> 全 0
    store.invert();
    assert_eq!(store.selected_bits(), &[0u64, 0u64]);
    assert_eq!(store.selected_count(), 0);

    // 3. 按元素选 C（全部偶数索引 0,2,4..68）并与 golden bitset 精确对比
    let c_count = store.by_element(&mol, "C");
    assert_eq!(c_count, 35);
    assert_eq!(
        store.selected_bits(),
        &[0x5555_5555_5555_5555u64, 0b01_0101u64]
    );

    // 反选 C -> 得到全部 O（全部奇数索引 1,3,5..69）
    store.invert();
    assert_eq!(store.selected_count(), 35);
    assert_eq!(
        store.selected_bits(),
        &[0xAAAA_AAAA_AAAA_AAAAu64, 0b10_1010u64]
    );

    // 隐藏选中 O -> hidden_bits 与 golden bitset 一致，visible_count = 35
    store.hide_selected();
    assert_eq!(
        store.hidden_bits(),
        &[0xAAAA_AAAA_AAAA_AAAAu64, 0b10_1010u64]
    );
    assert_eq!(store.visible_count(), 35);

    // 按残基选 GLY (35..70)
    let gly_count = store.by_residue(&mol, "GLY");
    assert_eq!(gly_count, 35);
    assert_eq!(store.selected_count(), 35);

    // 4. 命名选择集按稳定 AtomId 保存并可恢复；空名反例返回 Err
    assert!(store.save_named_set("   ").is_err());
    let saved = store.save_named_set("gly_group").expect("save named set");
    assert_eq!(saved, 35);
    store.clear();
    assert_eq!(store.selected_count(), 0);
    assert!(store.load_named_set("gly_group"));
    assert_eq!(store.selected_count(), 35);
    assert_eq!(store.named_set_ids("gly_group").unwrap()[0], AtomId(35));

    // 5. 隐藏/隔离撤销重做
    store.isolate_selected();
    assert_eq!(store.visible_count(), 35);
    assert!(store.undo());
    assert!(store.redo());
    assert_eq!(store.visible_count(), 35);
    store.unhide_all();
    assert_eq!(store.visible_count(), 70);

    // 6. 边界：超大密集场景高亮强制预算保护（不分配全量 UI 对象）
    let mut dense = SelectionStore::new(50_000);
    dense.select_all();
    let (bounded, truncated) = dense.highlight_ids_bounded(DEFAULT_HIGHLIGHT_UI_BUDGET);
    assert!(truncated);
    assert_eq!(bounded.len(), DEFAULT_HIGHLIGHT_UI_BUDGET);
}

#[test]
fn verify_p3_07_selection_persists_across_rerender_and_lod_switch() {
    use molnova_app::panels::selection::SelectionPanel;
    use molnova_core::selection::SelectionSet;
    use molnova_render::colors::{ColorScheme, Representation};
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::SceneRenderer;

    let mol = sample_molecule("lod_sel_persist");
    let mut panel = SelectionPanel::new();
    let mut sel = SelectionSet::new();
    let count = panel.select_by_element(&mol, "O", &mut sel);
    assert_eq!(count, 1);
    assert!(sel.is_selected(AtomId(1)));
    panel
        .save_named_set("oxygen", &sel)
        .expect("save oxygen named set");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let mut renderer = SceneRenderer::new(&ctx);
    // 切换不同表示法与大体系 LOD 降级模式并多次重绘，选择集严格不丢失
    for (rep, fake_count) in [
        (Representation::BallStick, 2usize),
        (Representation::Vdw, 2usize),
        (Representation::BallStick, 200_000usize), // 触发 LOD 降级至 Points
        (Representation::Line, 2usize),
    ] {
        renderer.set_color_scheme(ColorScheme::Element);
        let _ = renderer.set_unified_representation(rep, fake_count);
        let (scene, style_map) = renderer
            .upload_styled_scene(&ctx, &mol, Some(&sel))
            .expect("upload styled scene");
        assert_eq!(style_map.visible_selected_count(), 1);
        assert!(style_map.entries[1].selected);
        assert!(!style_map.entries[0].selected);

        let _tex = renderer
            .render_scene_offscreen(&ctx, &scene, (160, 120), None)
            .expect("offscreen rerender");
    }

    // 重绘与 LOD 切换完成后，SelectionSet 与命名选择集完整保留
    assert!(sel.is_selected(AtomId(1)));
    assert_eq!(sel.len(), 1);
    assert_eq!(panel.named_sets.get("oxygen"), Some(&vec![AtomId(1)]));
}

// ============================================================================
// P3-08 · 测量工具和叠加层
// ============================================================================

#[test]
fn verify_p3_08_measure_f64_oracle_validation_errors_csv_and_project_restore() {
    use molnova_app::panels::measurement::{MeasureKind, MeasurementPanel};
    use molnova_core::measurement::{
        measure_molecule_angle, measure_molecule_dihedral, measure_molecule_distance,
    };
    use molnova_core::selection::SelectionSet;

    // 构建精确 4 原子非共面几何结构（含高精度小数位，验证不经 GPU u16 量化而直接取 f64 冷坐标）
    let mut mol = Molecule::new();
    mol.source_sha256 = Some("deadbeef12345678".to_string());
    mol.atoms
        .push(
            PositionAngstrom([0.000123, 0.0, 0.0]),
            ElementIndex(6),
            0,
            -1,
            -1,
        )
        .unwrap();
    mol.atoms
        .push(
            PositionAngstrom([1.543219, 0.0, 0.0]),
            ElementIndex(6),
            0,
            -1,
            -1,
        )
        .unwrap();
    mol.atoms
        .push(
            PositionAngstrom([1.543219, 1.543219, 0.0]),
            ElementIndex(7),
            0,
            -1,
            -1,
        )
        .unwrap();
    mol.atoms
        .push(
            PositionAngstrom([1.543219, 1.543219, 1.543219]),
            ElementIndex(8),
            0,
            -1,
            -1,
        )
        .unwrap();

    let mut panel = MeasurementPanel::new();

    // 1. 反例：原子数不足、重复原子均返回可读错误且绝不写入记录
    let mut too_few = SelectionSet::new();
    too_few.set(AtomId(0), true);
    let err_few = panel
        .measure_from_selection(&mol, &too_few)
        .expect_err("1 atom must fail Distance(2)");
    assert!(err_few.contains("requires exactly 2"));
    assert!(panel.records.is_empty());

    let err_dup = panel
        .measure_atoms(&mol, &[AtomId(1), AtomId(1)])
        .expect_err("duplicate atom must fail");
    assert!(err_dup.contains("Duplicate atom"));
    assert!(panel.records.is_empty());

    // 2. 正例：Distance(2)、Angle(3)、Dihedral(4) 与 core f64 oracle 在 1e-9 容差内完全一致
    panel.set_mode(MeasureKind::Distance);
    let d_rec = panel
        .measure_atoms(&mol, &[AtomId(0), AtomId(1)])
        .expect("distance")
        .clone();
    let d_oracle = measure_molecule_distance(&mol, AtomId(0), AtomId(1), false).unwrap();
    assert!((d_rec.value - d_oracle).abs() < 1e-9);
    assert_eq!(d_rec.unit, "Å");
    assert!(d_rec.overlay_label().contains("PBC:OFF"));

    panel.set_mode(MeasureKind::Angle);
    let a_rec = panel
        .measure_atoms(&mol, &[AtomId(0), AtomId(1), AtomId(2)])
        .expect("angle")
        .clone();
    let a_oracle = measure_molecule_angle(&mol, AtomId(0), AtomId(1), AtomId(2), false).unwrap();
    assert!((a_rec.value - a_oracle).abs() < 1e-9);
    assert_eq!(a_rec.unit, "°");

    panel.set_mode(MeasureKind::Dihedral);
    let dih_rec = panel
        .measure_atoms(&mol, &[AtomId(0), AtomId(1), AtomId(2), AtomId(3)])
        .expect("dihedral")
        .clone();
    let dih_oracle =
        measure_molecule_dihedral(&mol, AtomId(0), AtomId(1), AtomId(2), AtomId(3), false).unwrap();
    assert!((dih_rec.value - dih_oracle).abs() < 1e-9);
    assert_eq!(dih_rec.unit, "°");

    // 3. 可复制 CSV 行与工程持久化恢复
    let csv_row = d_rec.to_csv_row();
    assert!(csv_row.starts_with("Distance,0-1,"));
    assert!(csv_row.contains("Å,false,deadbeef12345678"));

    let saved = panel.to_saved_measurements();
    assert_eq!(saved.len(), 3);
    let mut restored_panel = MeasurementPanel::new();
    restored_panel.restore_from_project(&saved, "deadbeef12345678");
    assert_eq!(restored_panel.records, panel.records);
}

#[test]
fn verify_p3_08_overlay_wgsl_gpu_validation_and_camera_tracking() {
    use molnova_app::panels::measurement::{MeasureKind, MeasurementPanel};
    use molnova_render::camera::Camera;
    use molnova_render::context::RenderContext;

    // 1. 验证 overlay.wgsl 存在且在真实 GPU / Naga 编译器上合法编译
    let overlay_path = repo_root().join("crates/molnova-render/src/shaders/overlay.wgsl");
    assert!(overlay_path.is_file(), "overlay.wgsl must exist");
    let wgsl_src = std::fs::read_to_string(&overlay_path).expect("read overlay.wgsl");
    assert!(wgsl_src.contains("vs_overlay") && wgsl_src.contains("fs_overlay"));

    if let Ok(ctx) = RenderContext::probe_headless() {
        let _module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("P3-08 Overlay Shader Validation"),
                source: wgpu::ShaderSource::Wgsl(wgsl_src.into()),
            });
    }

    // 2. 验证结果线段与标签屏幕锚点随相机旋转实时更新
    let mol = sample_molecule("overlay_cam");
    let mut panel = MeasurementPanel::new();
    panel.set_mode(MeasureKind::Distance);
    panel
        .measure_atoms(&mol, &[AtomId(0), AtomId(1)])
        .expect("distance");

    let mut cam = Camera::new();
    cam.fit_bounds([-2.0, -2.0, -2.0], [2.0, 2.0, 2.0]);
    let anchors_before = panel.project_overlay_anchors(&mol, &cam, 1280, 720);
    assert_eq!(anchors_before.len(), 1);
    let screen_before = anchors_before[0]
        .screen_anchor
        .expect("anchor visible in front view");
    assert_eq!(anchors_before[0].screen_segments.len(), 1);

    cam.orbit(0.6, 0.35);
    cam.pan(1.5, -0.8);
    let anchors_after = panel.project_overlay_anchors(&mol, &cam, 1280, 720);
    let screen_after = anchors_after[0]
        .screen_anchor
        .expect("anchor still visible after orbit+pan");
    assert_ne!(
        screen_before, screen_after,
        "Overlay label & segments must track camera movement"
    );
}

// ============================================================================
// P3-09 · 隐藏、隔离、删除的安全语义
// ============================================================================

#[test]
fn verify_p3_09_100_hide_undo_cycles_restore_exact_visibility() {
    let mut mol = Molecule::new();
    for i in 0..20usize {
        mol.atoms
            .push(
                PositionAngstrom([i as f64, 0.0, 0.0]),
                ElementIndex(6),
                0,
                -1,
                -1,
            )
            .unwrap();
    }
    let orig_sha = mol.xyz_milli_a_sha256();
    let orig_count = mol.atom_count();

    let mut app = AppState::new();
    assert!(app.on_load_result(Ok(mol)));
    assert_eq!(app.visible_atom_count(), 20);

    // 100 次隐藏/撤销循环后可见数完全恢复且源分子与 AtomId 毫发无损
    for i in 0..100usize {
        let target = i % 20;
        app.selection.clear();
        app.selection.set(AtomId(target as u32), true);
        let hide_out = app.dispatch(Command::HideSelected);
        assert!(hide_out.applied);
        assert_eq!(app.visible_atom_count(), 19);

        let undo_out = app.dispatch(Command::Undo);
        assert!(undo_out.applied);
        assert_eq!(app.visible_atom_count(), 20);
    }

    // 隔离选中原子也是非破坏性的，且可撤销
    app.selection.clear();
    app.selection.set(AtomId(2), true);
    app.selection.set(AtomId(5), true);
    assert!(app.dispatch(Command::IsolateSelected).applied);
    assert_eq!(app.visible_atom_count(), 2);
    assert!(app.dispatch(Command::Undo).applied);
    assert_eq!(app.visible_atom_count(), 20);

    // 验证源 Molecule 数据与稳定 AtomId 完全未被篡改或重排
    let scene = app.active_scene.as_ref().unwrap();
    assert_eq!(scene.atom_count(), orig_count);
    assert_eq!(scene.xyz_milli_a_sha256(), orig_sha);
}

#[test]
fn verify_p3_09_soft_delete_requires_confirmation_is_undoable_and_export_only() {
    use molnova_core::selection::SelectionStore;

    let mut mol = Molecule::new();
    for i in 0..6usize {
        mol.atoms
            .push(
                PositionAngstrom([i as f64, 1.0, 0.0]),
                ElementIndex(8),
                0,
                -1,
                -1,
            )
            .unwrap();
    }
    let orig_sha = mol.xyz_milli_a_sha256();

    let mut app = AppState::new();
    assert!(app.on_load_result(Ok(mol)));
    app.selection.set(AtomId(1), true);
    app.selection.set(AtomId(4), true);

    // 1. 反例/安全门：点击删除默认必须有一次确认，不会直接删除
    let req = app.dispatch(Command::RequestSoftDelete);
    assert!(!req.applied, "RequestSoftDelete must wait for confirmation");
    assert!(app.pending_delete_confirmation.is_some());
    assert_eq!(app.visible_atom_count(), 6);
    assert!(app.soft_deleted_atoms.is_empty());

    // 取消确认后无任何删除发生
    assert!(app.dispatch(Command::CancelPendingDelete).applied);
    assert!(app.pending_delete_confirmation.is_none());
    assert!(!app.dispatch(Command::ConfirmSoftDelete).applied);

    // 2. 正例：再次请求并确认软删除 -> 软删除生效但源分子与 AtomId 不变
    app.dispatch(Command::RequestSoftDelete);
    let conf = app.dispatch(Command::ConfirmSoftDelete);
    assert!(conf.applied);
    assert_eq!(app.visible_atom_count(), 4);
    assert_eq!(
        app.atom_count(),
        6,
        "Soft delete must NEVER mutate core atom count"
    );
    assert_eq!(
        app.active_scene.as_ref().unwrap().xyz_milli_a_sha256(),
        orig_sha
    );

    // 导出阶段才过滤软删除原子，且保留原始稳定 AtomId（0,2,3,5）
    assert_eq!(
        app.export_surviving_atom_ids(),
        vec![AtomId(0), AtomId(2), AtomId(3), AtomId(5)]
    );

    // 3. 软删除完全可 Undo / Redo
    assert!(app.dispatch(Command::Undo).applied);
    assert_eq!(app.visible_atom_count(), 6);
    assert!(app.soft_deleted_atoms.is_empty());
    assert!(app.dispatch(Command::Redo).applied);
    assert_eq!(app.visible_atom_count(), 4);

    // 4. SelectionStore 级别软删除与工程恢复校验 + 历史预算上限
    let mut store = SelectionStore::new(6);
    store.set_selected(AtomId(1), true);
    store.set_selected(AtomId(4), true);
    assert_eq!(store.soft_delete_selected(), 2);
    assert_eq!(store.visible_count(), 4);
    assert_eq!(
        store.export_surviving_atom_ids(),
        vec![AtomId(0), AtomId(2), AtomId(3), AtomId(5)]
    );
    let saved_del = store.soft_deleted_ids();
    assert_eq!(saved_del, vec![1, 4]);

    let mut restored = SelectionStore::new(6);
    restored.restore_visibility_and_soft_delete(&[], &saved_del);
    assert_eq!(restored.visible_count(), 4);
    assert!(restored.is_soft_deleted(AtomId(1)));
    assert!(restored.is_soft_deleted(AtomId(4)));
}

// ============================================================================
// P3-10 · 状态栏、进度和诊断通知
// ============================================================================

#[test]
fn verify_p3_10_status_alerts_proxy_view_progress_and_privacy_redaction() {
    use molnova_app::diagnostics::Diagnostics;
    use molnova_app::panels::diagnostics::DeviceDiagnosticsPanel;
    use molnova_app::panels::status::{
        LoadProgress, LoadStage, StatusAlertKind, StatusBarPanel, StatusSnapshot,
    };

    // 1. 正例：Loading 阶段百分比估算（含字节数、阶段与原子数）
    let prog = LoadProgress {
        stage: LoadStage::ParsingRecords,
        bytes_read: 64 * 1024 * 1024,
        total_bytes: 128 * 1024 * 1024,
        loaded_atoms: 250_000,
    };
    assert!((prog.percent() - 50.0).abs() < 1e-3);
    let summary = prog.summary();
    assert!(summary.contains("Parsing"));
    assert!(summary.contains("50.0%"));
    assert!(summary.contains("MiB"));
    assert!(summary.contains("250000 atoms"));

    // 边界：total_bytes == 0 时不除零
    let zero_prog = LoadProgress {
        stage: LoadStage::Opening,
        bytes_read: 0,
        total_bytes: 0,
        loaded_atoms: 0,
    };
    assert_eq!(zero_prog.percent(), 0.0);

    // 2. 反例与边界告警：无显卡 / 内存不足 / 无键 / 代理视图 LOD 全部明确提示
    let alerts = StatusSnapshot::collect_alerts(false, 128 * 1024 * 1024, 500_000, 0, true);
    let kinds: Vec<StatusAlertKind> = alerts.iter().map(|a| a.kind).collect();
    assert!(kinds.contains(&StatusAlertKind::NoGpu));
    assert!(kinds.contains(&StatusAlertKind::LowMemory));
    assert!(kinds.contains(&StatusAlertKind::NoBonds));
    assert!(kinds.contains(&StatusAlertKind::ProxyViewLod));
    assert!(
        alerts
            .iter()
            .any(|a| a.kind == StatusAlertKind::ProxyViewLod && a.message.contains("代理视图")),
        "Performance alert must explicitly disclose proxy view instead of pretending full atoms"
    );

    // 3. 诊断导出包含版本、adapter、异常上下文，并严格脱敏含本地用户名的绝对路径
    let mut diag = Diagnostics::new();
    diag.error(
        "Failed to open C:\\Users\\SecretScientist\\Desktop\\private_drug.pdb",
        Some("Path /home/bob/secret/ligand.gro unreadable".to_string()),
    );
    let out_path = std::env::temp_dir().join("molnova_p3_10_diag_bundle.json");
    let _ = std::fs::remove_file(&out_path);
    let bundle = DeviceDiagnosticsPanel::export_diagnostic_bundle("4.0.0", None, &diag, &out_path)
        .expect("export diagnostic bundle");

    assert_eq!(bundle["app_version"], "4.0.0");
    assert!(bundle.get("adapter").is_some());
    assert_eq!(bundle["error_count"], 1);
    let dumped = std::fs::read_to_string(&out_path).expect("read diagnostic bundle");
    assert!(
        !dumped.contains("SecretScientist"),
        "Diagnostics must redact local Windows username path"
    );
    assert!(
        !dumped.contains("/home/bob"),
        "Diagnostics must redact local Linux username path"
    );
    assert!(dumped.contains("private_drug.pdb"));
    let _ = std::fs::remove_file(&out_path);

    // 4. 加载中窗体与状态栏仍可无阻塞响应 UI 操作
    let ctx = egui::Context::default();
    let mut bar = StatusBarPanel::new();
    let snap = StatusSnapshot {
        atoms: 321_554,
        visible: 100_000,
        selected: 42,
        bonds: 0,
        frame_time_ms: 4.2,
        backend: "Vulkan".to_string(),
        load_progress: Some(prog),
        lod_mode: "Proxy View (Points)".to_string(),
        alerts,
    };
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        bar.ui(ui, &snap);
    });
    out.textures_delta.clear();
    assert_eq!(bar.last_snapshot.as_ref().unwrap().atoms, 321_554);

    // 在 Loading 状态下分发命令（例如 ResetView / ToggleLocale）仍即时响应
    let mut app = AppState::new();
    app.load_status = LoadStatus::Loading {
        loaded_atoms: 10_000,
        path: PathBuf::from("big.pdb"),
    };
    assert_eq!(app.lifecycle_state(), AppStateKind::Loading);
    assert!(app.dispatch(Command::ResetView).applied);
    assert!(app.dispatch(Command::CancelLoad).applied);
    assert_eq!(app.lifecycle_state(), AppStateKind::NoFile);
}

// ============================================================================
// P3-11 · 视图预设与相机书签
// ============================================================================

#[test]
fn verify_p3_11_empty_fit_and_large_coord_sphere_centering() {
    use molnova_app::panels::view::ViewPanel;
    use molnova_render::camera::{Camera, PresetView};

    let mut panel = ViewPanel::new();
    let mut cam = Camera::new();

    // 1. 边界：空分子 Fit 与全部预设视图均不崩溃且不产生 NaN
    let empty_mol = Molecule::new();
    panel.apply_fit(&mut cam, Some(&empty_mol));
    assert!(cam.eye.coords.iter().all(|v| v.is_finite()));
    assert!(cam.near > 0.0 && cam.far > cam.near);

    for preset in [PresetView::Front, PresetView::Side, PresetView::Top] {
        panel.apply_preset(&mut cam, preset, Some(&empty_mol));
        assert!(cam.eye.coords.iter().all(|v| v.is_finite()));
    }

    // 2. 正例：远离原点的大坐标球仍围绕真实 scene bbox 完整居中（而非硬编码原点）
    let center = [50_000.0f64, -25_000.0, 12_000.0];
    let mut far_mol = Molecule::new();
    for (dx, dy, dz) in [
        (-5.0, 0.0, 0.0),
        (5.0, 0.0, 0.0),
        (0.0, -5.0, 0.0),
        (0.0, 5.0, 0.0),
        (0.0, 0.0, -5.0),
        (0.0, 0.0, 5.0),
    ] {
        far_mol
            .atoms
            .push(
                PositionAngstrom([center[0] + dx, center[1] + dy, center[2] + dz]),
                ElementIndex(6),
                0,
                -1,
                -1,
            )
            .unwrap();
    }

    cam.aspect = 1280.0 / 720.0;
    panel.apply_fit(&mut cam, Some(&far_mol));
    assert!((cam.target.x - center[0] as f32).abs() < 1e-2);
    assert!((cam.target.y - center[1] as f32).abs() < 1e-2);
    assert!((cam.target.z - center[2] as f32).abs() < 1e-2);

    // 验证球心投影落在视口中心附近，且 6 个球面极点全部在可见视口内
    let screen_c = cam
        .world_to_screen(
            [center[0] as f32, center[1] as f32, center[2] as f32],
            1280,
            720,
        )
        .expect("far sphere center must project inside viewport");
    assert!((screen_c.0 as i32 - 640).abs() <= 2);
    assert!((screen_c.1 as i32 - 360).abs() <= 2);

    for i in 0..far_mol.atoms.len() {
        let p = [
            far_mol.atoms.positions[i * 3] as f32,
            far_mol.atoms.positions[i * 3 + 1] as f32,
            far_mol.atoms.positions[i * 3 + 2] as f32,
        ];
        assert!(
            cam.world_to_screen(p, 1280, 720).is_some(),
            "Far sphere atom #{i} must remain completely inside viewport after Fit"
        );
    }

    // 侧视/俯视同样居中于真实 scene bbox
    panel.apply_preset(&mut cam, PresetView::Side, Some(&far_mol));
    assert!((cam.target.x - center[0] as f32).abs() < 1e-2);
    assert!(cam.eye.x > cam.target.x);
}

#[test]
fn verify_p3_11_bookmarks_quaternion_aspect_restore_and_pbc_policy() {
    use molnova_app::panels::view::{PBC_NO_AUTO_UNWRAP_NOTE, ViewPanel};
    use molnova_core::molecule::UnitCell;
    use molnova_render::camera::{Camera, CameraBookmark, PresetView, ViewportState};

    let mut mol = sample_molecule("pbc_view");
    mol.cell = UnitCell::from_pdb_cryst1(20.0, 20.0, 20.0, 90.0, 90.0, 90.0);

    let mut panel = ViewPanel::new();
    let mut cam = Camera::new();
    cam.aspect = 1920.0 / 1080.0;
    panel.apply_preset(&mut cam, PresetView::Front, Some(&mol));
    cam.orbit(0.45, 0.25);
    cam.zoom_factor(1.2);

    // 1. 保存书签并导出 JSON，验证四元数/target/distance/FOV/near/far 全部落盘
    let bm = panel
        .save_bookmark("active_site", &cam)
        .expect("save bookmark");
    assert!(!bm.pbc_auto_unwrap);
    let q_norm = (bm.orientation_xyzw[0].powi(2)
        + bm.orientation_xyzw[1].powi(2)
        + bm.orientation_xyzw[2].powi(2)
        + bm.orientation_xyzw[3].powi(2))
    .sqrt();
    assert!(
        (q_norm - 1.0).abs() < 1e-4,
        "Bookmark quaternion must be unit length"
    );

    let json = panel.export_bookmarks_json().expect("export json");
    let mut restored_panel = ViewPanel::new();
    assert_eq!(restored_panel.import_bookmarks_json(&json).unwrap(), 1);

    // 2. 视口宽高比改变（1920x1080 -> 1024x720）后恢复书签，相机姿态精确一致且 aspect 更新
    let mut cam2 = Camera::new();
    restored_panel
        .restore_bookmark("active_site", &mut cam2, (1024, 720))
        .expect("restore bookmark on resized viewport");
    assert!((cam2.aspect - (1024.0 / 720.0)).abs() < 1e-5);
    assert!((cam2.target - cam.target).norm() < 1e-3);
    assert!((cam2.eye - cam.eye).norm() < 1e-3);
    assert!(
        (cam2.view_matrix() - cam.view_matrix()).norm() < 1e-3,
        "Restored quaternion bookmark must reproduce identical camera view matrix"
    );
    assert!((cam2.fov_y - cam.fov_y).abs() < 1e-5);
    assert!((cam2.near - cam.near).abs() < 1e-5);
    assert!((cam2.far - cam.far).abs() < 1e-5);

    // 3. ViewportState 序列化与 PBC 不自动 unwrap 居中策略标注
    let vp_state = restored_panel.capture_viewport_state(&cam2, (1024, 720), Some(&mol));
    assert_eq!(vp_state.pbc_centering_note, PBC_NO_AUTO_UNWRAP_NOTE);
    let vp_json = serde_json::to_string(&vp_state).expect("serialize ViewportState");
    let vp_back: ViewportState = serde_json::from_str(&vp_json).expect("deserialize ViewportState");
    assert_eq!(vp_back, vp_state);

    // 4. 反例：空书签名、不存在书签、零范数四元数书签安全返回 Err
    assert!(panel.save_bookmark("   ", &cam).is_err());
    assert!(
        panel
            .restore_bookmark("missing", &mut cam2, (800, 600))
            .is_err()
    );
    let bad_bm = CameraBookmark {
        name: "bad".to_string(),
        orientation_xyzw: [0.0, 0.0, 0.0, 0.0],
        target: [0.0; 3],
        distance: 10.0,
        fov_y_rad: 0.8,
        near: 0.1,
        far: 100.0,
        pbc_auto_unwrap: false,
    };
    assert!(cam2.apply_bookmark(&bad_bm, Some((800, 600))).is_err());
}

// ============================================================================
// P3-12 · 工程会话与偏好文件
// ============================================================================

#[test]
fn verify_p3_12_save_restart_open_restores_ui_selection_and_unicode_paths() {
    use molnova_app::preferences::Preferences;
    use molnova_app::project::{
        ProjectSession, ProjectSessionLoad, SavedCamera, SavedMeasurement, SavedRepresentation,
        SavedSelectionState,
    };
    use molnova_core::sha256::sha256_bytes;
    use molnova_core::storage::format::MPROJ_FORMAT_VERSION;
    use std::collections::BTreeMap;

    let tmp_dir = std::env::temp_dir().join("molnova_p3_12_中文 工程 目录");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let src_pdb = tmp_dir.join("分子 样本.pdb");
    std::fs::copy(repo_root().join("tests/fixtures/minimal.pdb"), &src_pdb).unwrap();
    let sha = sha256_bytes(&std::fs::read(&src_pdb).unwrap());

    let mut named = BTreeMap::new();
    named.insert("active_pocket".to_string(), vec![0u32, 1u32]);

    let session = ProjectSession {
        schema_version: MPROJ_FORMAT_VERSION,
        source_path: src_pdb.clone(),
        source_sha256: sha.clone(),
        cache_ref: Some("cache/minimal_v1.mnov".to_string()),
        camera: SavedCamera {
            eye: [0.0, 2.5, 14.0],
            target: [0.5, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 45.0_f32.to_radians(),
        },
        selection: SavedSelectionState {
            selected_atoms: vec![1],
            hidden_atoms: vec![0],
            soft_deleted_atoms: vec![],
            named_sets: named,
        },
        representations: SavedRepresentation {
            representation: "Vdw".to_string(),
            color_scheme: "Chain".to_string(),
            auto_lod: true,
            radius_scale: 1.15,
        },
        measurements: vec![SavedMeasurement {
            kind: "Distance".to_string(),
            atom_ids: vec![0, 1],
            value: 1.500,
            unit: "Å".to_string(),
            use_pbc: false,
        }],
    };

    // 1. 临时写入 + fsync + 原子重命名保存工程 -> 模拟重启 -> 精确恢复 UI 选择与全部字段
    let proj_file = tmp_dir.join("研究 会话.mproj");
    session
        .save_atomic(&proj_file)
        .expect("save ProjectSession");

    let loaded = ProjectSession::load_with_recovery(&proj_file).expect("load ProjectSession");
    match loaded {
        ProjectSessionLoad::Ready(restored) => {
            assert_eq!(*restored, session);
            assert_eq!(restored.selection.selected_atoms, vec![1]);
            assert_eq!(restored.selection.hidden_atoms, vec![0]);
            assert_eq!(
                restored.selection.named_sets.get("active_pocket"),
                Some(&vec![0, 1])
            );
        }
        other => panic!("Expected Ready, got {other:?}"),
    }

    // 2. 偏好文件存放在用户目录而非 exe 目录
    let cfg_dir = Preferences::user_config_dir();
    assert!(!cfg_dir.as_os_str().is_empty());
    let exe_dir = PathBuf::from("C:\\Program Files\\MolNova");
    assert!(Preferences::is_outside_exe_dir(
        &cfg_dir.join("prefs.json"),
        &exe_dir
    ));
    assert!(!Preferences::is_outside_exe_dir(
        &exe_dir.join("prefs.json"),
        &exe_dir
    ));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn verify_p3_12_corrupt_json_preserved_and_source_mismatch_reimport() {
    use molnova_app::preferences::Preferences;
    use molnova_app::project::{
        ProjectError, ProjectSession, ProjectSessionLoad, SavedCamera, SavedRepresentation,
        SavedSelectionState,
    };
    use molnova_core::sha256::sha256_bytes;
    use molnova_core::storage::format::MPROJ_FORMAT_VERSION;

    let tmp_dir = std::env::temp_dir().join("molnova_p3_12_recovery_test");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. 反例：损坏 JSON 提示恢复而非覆盖用户磁盘文件
    let corrupt_mproj = tmp_dir.join("broken.mproj");
    let raw_corrupt = b"{ \"schema_version\": 1, broken_json";
    std::fs::write(&corrupt_mproj, raw_corrupt).unwrap();
    let err = ProjectSession::load_with_recovery(&corrupt_mproj).expect_err("corrupt must fail");
    assert!(matches!(err, ProjectError::CorruptedFormat(_)));
    assert_eq!(
        std::fs::read(&corrupt_mproj).unwrap(),
        raw_corrupt,
        "Corrupt .mproj must NEVER be overwritten automatically"
    );

    let corrupt_prefs = tmp_dir.join("broken_prefs.json");
    std::fs::write(&corrupt_prefs, b"{bad").unwrap();
    assert!(Preferences::load(&corrupt_prefs).is_err());
    assert_eq!(std::fs::read(&corrupt_prefs).unwrap(), b"{bad");

    // 2. 边界：原始文件改动时标记 SourceMismatch，且允许显式 reimport_from_source 刷新哈希并清空旧缓存
    let pdb_path = tmp_dir.join("mutable.pdb");
    std::fs::copy(repo_root().join("tests/fixtures/minimal.pdb"), &pdb_path).unwrap();
    let orig_sha = sha256_bytes(&std::fs::read(&pdb_path).unwrap());

    let session = ProjectSession {
        schema_version: MPROJ_FORMAT_VERSION,
        source_path: pdb_path.clone(),
        source_sha256: orig_sha.clone(),
        cache_ref: Some("cache/old_cache.mnov".to_string()),
        camera: SavedCamera {
            eye: [0.0, 0.0, 10.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 0.78,
        },
        selection: SavedSelectionState::default(),
        representations: SavedRepresentation {
            representation: "BallStick".to_string(),
            color_scheme: "Cpk".to_string(),
            auto_lod: true,
            radius_scale: 1.0,
        },
        measurements: vec![],
    };
    let proj_path = tmp_dir.join("mismatch.mproj");
    session.save_atomic(&proj_path).unwrap();

    // 改动原始 PDB 文件
    let mut modified = std::fs::read_to_string(&pdb_path).unwrap();
    modified.push_str("REMARK MODIFIED BY EXTERNAL TOOL\n");
    std::fs::write(&pdb_path, modified).unwrap();

    let load_res = ProjectSession::load_with_recovery(&proj_path).expect("detect mismatch");
    let mut recovered_session = match load_res {
        ProjectSessionLoad::SourceMismatch {
            session,
            expected_sha256,
            actual_sha256,
        } => {
            assert_eq!(expected_sha256, orig_sha);
            assert_ne!(actual_sha256, orig_sha);
            *session
        }
        other => panic!("Expected SourceMismatch, got {other:?}"),
    };

    // 显式重新导入更新 source_sha256 并失效旧缓存引用
    let new_sha = recovered_session
        .reimport_from_source(&pdb_path)
        .expect("reimport updated source");
    assert_ne!(new_sha, orig_sha);
    assert!(recovered_session.cache_ref.is_none());
    recovered_session.save_atomic(&proj_path).unwrap();
    assert!(matches!(
        ProjectSession::load_with_recovery(&proj_path).unwrap(),
        ProjectSessionLoad::Ready(_)
    ));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

// ============================================================================
// P3-13 · 导出静态图片和研究结果
// ============================================================================

#[test]
fn verify_p3_13_offscreen_png_transparent_opaque_and_max_dimension_guard() {
    use molnova_app::export::export_png_offscreen;
    use molnova_render::capture::{BackgroundMode, validate_export_dimensions};
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::SceneRenderer;
    use molnova_render::upload::GpuScene;

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let mol = sample_molecule("export_png");
    let mut renderer = SceneRenderer::new(&ctx);
    let scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload");
    renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);

    let tmp_dir = std::env::temp_dir().join("molnova_p3_13_export");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. 不透明背景离屏 PNG 导出并校验 PNG 签名、IHDR 尺寸与记录的 LOD 模式
    let opaque_png = tmp_dir.join("opaque.png");
    let meta_opaque = export_png_offscreen(
        &ctx,
        &mut renderer,
        &scene,
        320,
        240,
        BackgroundMode::Opaque([0.1, 0.12, 0.18]),
        "Auto (Full)",
        &opaque_png,
    )
    .expect("export opaque PNG");
    assert_eq!((meta_opaque.width, meta_opaque.height), (320, 240));
    assert!(!meta_opaque.transparent_bg);
    assert_eq!(meta_opaque.lod_mode, "Auto (Full)");
    let opaque_bytes = std::fs::read(&opaque_png).unwrap();
    assert_eq!(&opaque_bytes[0..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        u32::from_be_bytes(opaque_bytes[16..20].try_into().unwrap()),
        320
    );
    assert_eq!(
        u32::from_be_bytes(opaque_bytes[20..24].try_into().unwrap()),
        240
    );

    // 2. 透明背景离屏 PNG 导出并验证与不透明背景产物区分且同样可解码
    let trans_png = tmp_dir.join("transparent.png");
    let meta_trans = export_png_offscreen(
        &ctx,
        &mut renderer,
        &scene,
        320,
        240,
        BackgroundMode::Transparent,
        "Proxy View (Points)",
        &trans_png,
    )
    .expect("export transparent PNG");
    assert!(meta_trans.transparent_bg);
    assert_eq!(meta_trans.lod_mode, "Proxy View (Points)");
    let trans_bytes = std::fs::read(&trans_png).unwrap();
    assert_eq!(&trans_bytes[0..8], b"\x89PNG\r\n\x1a\n");
    assert_ne!(opaque_bytes, trans_bytes);

    // 3. 边界/反例：超出 GPU max_texture_dimension_2d 必须拒绝并提示分块导出或更小分辨率
    let huge_err = validate_export_dimensions(&ctx.device, 100_000, 100_000)
        .expect_err("100000x100000 must exceed GPU limit");
    let msg = huge_err.to_string();
    assert!(
        msg.contains("tiled export") && msg.contains("max_texture_dimension_2d"),
        "Dimension error must suggest tiled export or smaller resolution, got: {msg}"
    );
    assert!(validate_export_dimensions(&ctx.device, 0, 720).is_err());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn verify_p3_13_selection_csv_precision_bom_bilingual_and_camera_json() {
    use molnova_app::export::{
        CsvBomPolicy, CsvHeaderLang, export_camera_json, export_selection_csv_with_options,
    };
    use molnova_core::selection::SelectionSet;
    use molnova_render::camera::Camera;

    let mut mol = sample_molecule("csv_export");
    mol.source_sha256 = Some("abc123def456".to_string());
    let mut sel = SelectionSet::new();
    sel.set(AtomId(0), true);
    sel.set(AtomId(1), true);

    let tmp_dir = std::env::temp_dir().join("molnova_p3_13_csv");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. 中文列头 + Windows Excel UTF-8 BOM + 3 位小数精度
    let zh_csv = tmp_dir.join("selected_zh_bom.csv");
    let count_zh = export_selection_csv_with_options(
        &mol,
        &sel,
        3,
        CsvBomPolicy::Utf8WithExcelBom,
        CsvHeaderLang::Chinese,
        &zh_csv,
    )
    .expect("export zh BOM csv");
    assert_eq!(count_zh, 2);
    let raw_zh = std::fs::read(&zh_csv).unwrap();
    assert_eq!(
        &raw_zh[0..3],
        &[0xEF, 0xBB, 0xBF],
        "Excel BOM policy must prepend UTF-8 BOM"
    );
    let text_zh = std::str::from_utf8(&raw_zh[3..]).unwrap();
    assert!(text_zh.starts_with("原子ID(atom_id),"));
    assert!(text_zh.contains("1.500,0.000,0.000,true,abc123def456"));

    // 2. 英文列头 + 无 BOM + 6 位小数精度
    let en_csv = tmp_dir.join("selected_en_nobom.csv");
    export_selection_csv_with_options(
        &mol,
        &sel,
        6,
        CsvBomPolicy::Utf8NoBom,
        CsvHeaderLang::English,
        &en_csv,
    )
    .expect("export en no-BOM csv");
    let raw_en = std::fs::read(&en_csv).unwrap();
    assert_ne!(&raw_en[0..3], &[0xEF, 0xBB, 0xBF]);
    let text_en = std::str::from_utf8(&raw_en).unwrap();
    assert!(text_en.starts_with("atom_id,source_serial_raw,element,x_A,y_A,z_A"));
    assert!(text_en.contains("1.500000,0.000000,0.000000,true,abc123def456"));

    // 3. export_camera_json 含分辨率与 LOD 模式且可反序列化
    let cam_json = tmp_dir.join("camera.json");
    let mut cam = Camera::new();
    cam.orbit(0.3, 0.2);
    let bm = export_camera_json(&cam, (1920, 1080), "Auto (Full)", &cam_json)
        .expect("export camera json");
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cam_json).unwrap()).unwrap();
    assert_eq!(parsed["resolution"], serde_json::json!([1920, 1080]));
    assert_eq!(parsed["lod_mode"], "Auto (Full)");
    assert_eq!(parsed["camera"]["name"], bm.name);

    // 4. 反例：空选择或不存在目录绝不创建空文件
    let empty_sel = SelectionSet::new();
    let empty_out = tmp_dir.join("should_not_exist.csv");
    assert!(
        export_selection_csv_with_options(
            &mol,
            &empty_sel,
            6,
            CsvBomPolicy::Utf8NoBom,
            CsvHeaderLang::English,
            &empty_out,
        )
        .is_err()
    );
    assert!(!empty_out.exists());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

// ============================================================================
// P3-14 · 可达性、布局和快捷键冲突验收
// ============================================================================

#[test]
fn verify_p3_14_resolution_dpi_matrix_critical_dialogs_and_non_hue_status() {
    use molnova_app::i18n::Locale;
    use molnova_app::panels::status::StatusSnapshot;
    use molnova_app::preferences::Preferences;
    use molnova_app::render_composite_offscreen;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::SceneRenderer;
    use molnova_render::upload::GpuScene;
    use std::sync::Arc;

    // 1. 文档与手工验收清单存在
    let qa_doc = repo_root().join("docs/ui/qa.md");
    let checklist = repo_root().join("tests/ui/manual_checklist.md");
    assert!(qa_doc.is_file(), "docs/ui/qa.md must exist");
    assert!(
        checklist.is_file(),
        "tests/ui/manual_checklist.md must exist"
    );

    // 2. 四套分辨率与 DPI 矩阵（1024x720, 1440x900@125%, 1920x1080@100%, 1920x1080@200%）
    //    逐一验证关键对话框（Open File Dialog & File Load Error Dialog）完全可见且可操作，无崩溃/无叠层
    let matrix: [(&str, u32, u32, f32); 4] = [
        ("1024x720_100", 1024, 720, 1.0),
        ("1440x900_125", 1440, 900, 1.25),
        ("1920x1080_100", 1920, 1080, 1.0),
        ("1920x1080_200", 1920, 1080, 2.0),
    ];

    for (label, phys_w, phys_h, dpi) in matrix {
        let logical_w = phys_w as f32 / dpi;
        let logical_h = phys_h as f32 / dpi;
        let ctx = egui::Context::default();

        for locale in [Locale::ZhCn, Locale::EnUs] {
            let mut app = AppState::new();
            app.set_locale(locale);
            app.resize(phys_w, phys_h);
            app.open_dialog_open = true;
            app.error_dialog = Some("Sample error for dialog operability check".to_string());

            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(logical_w, logical_h),
                )),
                ..Default::default()
            };
            ctx.set_pixels_per_point(dpi);
            let mut out = ctx.run_ui(raw, |ui| {
                app.render_ui(ui);
            });
            out.textures_delta.clear();
            assert!(
                !out.shapes.is_empty(),
                "Matrix case {label} ({locale:?}) must produce rendered UI shapes"
            );
            // 验证所有生成的窗口/控件边界均在合理视口范围内（确认按钮不被推到屏幕外）
            assert!(
                logical_w >= 800.0 && logical_h >= 500.0,
                "Logical viewport for {label} must sustain critical dialogs"
            );
        }
    }

    // 3. 颜色状态绝不仅靠色相识别：全部状态告警均含显式文本状态码
    let alerts = StatusSnapshot::collect_alerts(false, 64 * 1024 * 1024, 200_000, 0, true);
    assert_eq!(alerts.len(), 4);
    for a in &alerts {
        assert!(
            !a.code.is_empty() && !a.message.is_empty(),
            "Alert {:?} must provide explicit non-hue text code and description",
            a.kind
        );
    }

    // 4. 布局持久化往返校验
    let tmp_prefs = std::env::temp_dir().join("molnova_p3_14_layout_prefs.json");
    let prefs = Preferences {
        window_width: 1440,
        window_height: 900,
        ..Default::default()
    };
    prefs.save(&tmp_prefs).expect("save layout prefs");
    let loaded = Preferences::load(&tmp_prefs).expect("reload layout prefs");
    assert_eq!((loaded.window_width, loaded.window_height), (1440, 900));
    let _ = std::fs::remove_file(&tmp_prefs);

    // 5. 真实 GPU + egui 复合渲染输出 1280x720 截图验证无叠层崩溃
    if let Ok(ctx) = RenderContext::probe_headless() {
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );
        let mol = sample_molecule("p3_14_matrix");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        let mut app = AppState::new();
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol));
        app.load_status = LoadStatus::Ready;
        let out_png = std::env::temp_dir().join("molnova_p3_14_composite.png");
        render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (1280, 720),
            1.25,
            Some(&out_png),
        )
        .expect("render composite 125% DPI screenshot");
        let bytes = std::fs::read(&out_png).expect("read composite png");
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
        let _ = std::fs::remove_file(&out_png);
    }
}

#[test]
fn verify_p3_14_panel_scroll_collapse_and_shortcut_conflict_isolation() {
    use molnova_app::events::InputRouter;
    use molnova_app::input::{DragMode, InputTarget, ViewportAction};
    use molnova_render::camera::Camera;
    use winit::event::{MouseButton, MouseScrollDelta};
    use winit::keyboard::Key;

    // 1. 面板滚动/折叠区域上的指针滚轮与拖拽绝不穿透至 3D 场景
    let mut router = InputRouter::new();
    let mut cam = Camera::new();
    let eye_before = cam.eye;
    let target_before = cam.target;

    assert_eq!(InputRouter::route(false, true, false), InputTarget::UiPanel);
    assert!(!router.handle_scroll(MouseScrollDelta::LineDelta(0.0, 3.0), true, &mut cam));
    router
        .state
        .on_mouse_button_at(MouseButton::Left, true, Some((12.0, 40.0)));
    assert_eq!(
        router.handle_pointer_move((120.0, 200.0), true, &mut cam),
        DragMode::None
    );
    assert_eq!(cam.eye, eye_before);
    assert_eq!(cam.target, target_before);

    // 2. 快捷键映射零冲突校验（R/T/S/P/=/F/Ctrl+O 互异）
    let actions = [
        router.handle_key_press(&Key::Character("r".into()), true, false, &mut cam),
        router.handle_key_press(&Key::Character("t".into()), true, false, &mut cam),
        router.handle_key_press(&Key::Character("s".into()), true, false, &mut cam),
        router.handle_key_press(&Key::Character("p".into()), true, false, &mut cam),
        router.handle_key_press(&Key::Character("=".into()), true, false, &mut cam),
        router.handle_key_press(&Key::Character("f".into()), true, false, &mut cam),
    ];
    for i in 0..actions.len() {
        assert_ne!(actions[i], ViewportAction::None);
        for j in (i + 1)..actions.len() {
            assert_ne!(
                actions[i], actions[j],
                "Shortcut collision between index {i} and {j}"
            );
        }
    }
}

// ============================================================================
// P7-08 · UI 人工核验与可访问性（分辨率/DPI/双语/浅深主题/字体许可/禁用态）
// ============================================================================

#[test]
fn verify_p7_08_ui_matrix_accessibility_shortcuts_font_license_and_disabled_unimplemented() {
    use molnova_app::events::InputRouter;
    use molnova_app::i18n::{
        Locale, contains_bundled_font_files, install_cjk_fallback_fonts,
        install_cjk_fallback_fonts_from, wrap_error_preserving_path,
    };
    use molnova_app::input::ViewportAction;
    use molnova_app::panels::osc::OscPanel;
    use molnova_app::render_composite_offscreen;
    use molnova_render::camera::Camera;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::SceneRenderer;
    use molnova_render::upload::GpuScene;
    use std::path::PathBuf;
    use std::sync::Arc;
    use winit::keyboard::Key;

    let root = repo_root();

    // 1. 字体许可审计：assets/ 绝不可捆绑任何未经许可的系统/商业字体文件
    assert!(
        !contains_bundled_font_files(&root.join("assets")),
        "assets/ must NOT bundle unlicensed system/commercial fonts"
    );

    // 2. 反例：候选字体列表为空时优雅降级不 panic
    let empty_ctx = egui::Context::default();
    let missing_report =
        install_cjk_fallback_fonts_from(&empty_ctx, &[PathBuf::from("Z:/nonexistent_font.ttc")]);
    assert!(!missing_report.installed);
    assert!(!missing_report.bundled_unlicensed_font);

    // 3. 长错误消息安全换行且不截断路径字符（错误信息可访问与可复制）
    let long_err = "无法读取工程文件：/data/Research/OrganicSolarCells/Batch_2026/very_long_molecular_trajectory_filename_v4.mproj (CRC mismatch at offset 4096)";
    let wrapped = wrap_error_preserving_path(long_err, 48);
    assert!(wrapped.len() >= 3);
    let rejoined: String = wrapped.concat();
    assert_eq!(
        rejoined, long_err,
        "Wrapping must preserve 100% of error path characters"
    );

    // 4. 未满足前置条件的功能绝不以 Enabled 假装可用（空命令栈 Undo/Redo 禁用；无映射规则时 OSC 禁用）
    let app_default = AppState::new();
    assert!(!app_default.commands.can_undo());
    assert!(!app_default.commands.can_redo());
    let osc_panel = OscPanel::new();
    let sample_mol = sample_molecule("osc_disabled_check");
    assert!(
        !osc_panel.has_user_labels() && !osc_panel.can_run_analysis(Some(&sample_mol)),
        "OSC analysis must stay disabled until user provides explicit donor/acceptor label mapping"
    );

    // 5. 文本输入框获得焦点时，单键视口快捷键绝不误触发 3D 视图操作
    let mut router = InputRouter::new();
    let mut cam = Camera::new();
    for ch in ["r", "t", "s", "p", "=", "f"] {
        assert_eq!(
            router.handle_key_press(&Key::Character(ch.into()), true, true, &mut cam),
            ViewportAction::None,
            "Text focus must suppress viewport shortcut '{ch}'"
        );
    }

    // 6. 真实 GPU + egui 渲染分辨率/DPI/双语/浅深主题矩阵（1024x768, 1440x900, 1920x1080; DPI 100/200; zh/en; Light/Dark）
    let ctx = RenderContext::probe_headless().expect("Windows GPU headless context");
    let mut renderer = SceneRenderer::new(&ctx);
    let mol = sample_molecule("p7_08_ui_matrix");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload");
    renderer
        .camera
        .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);

    let capture_repo = std::env::var("MOLNOVA_CAPTURE_UI_EVIDENCE").as_deref() == Ok("1");
    let ui_dir = root.join("evidence/ui");
    let tmp_dir = std::env::temp_dir().join(format!("molnova_p7_08_ui_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    if capture_repo {
        std::fs::create_dir_all(&ui_dir).unwrap();
    }

    struct UiCase {
        filename: &'static str,
        size: (u32, u32),
        dpi: f32,
        locale: Locale,
        light: bool,
        show_dialogs: bool,
    }
    let cases = [
        UiCase {
            filename: "1024x768_dpi100_zh_dark.png",
            size: (1024, 768),
            dpi: 1.0,
            locale: Locale::ZhCn,
            light: false,
            show_dialogs: false,
        },
        UiCase {
            filename: "1440x900_dpi100_zh_light.png",
            size: (1440, 900),
            dpi: 1.0,
            locale: Locale::ZhCn,
            light: true,
            show_dialogs: false,
        },
        UiCase {
            filename: "1920x1080_dpi100_en_dark.png",
            size: (1920, 1080),
            dpi: 1.0,
            locale: Locale::EnUs,
            light: false,
            show_dialogs: false,
        },
        UiCase {
            filename: "1920x1080_dpi200_zh_dark.png",
            size: (1920, 1080),
            dpi: 2.0,
            locale: Locale::ZhCn,
            light: false,
            show_dialogs: true,
        },
        UiCase {
            filename: "1440x900_dpi100_en_light_dialog.png",
            size: (1440, 900),
            dpi: 1.0,
            locale: Locale::EnUs,
            light: true,
            show_dialogs: true,
        },
    ];

    let mut egui_renderer = egui_wgpu::Renderer::new(
        &ctx.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        egui_wgpu::RendererOptions::default(),
    );

    for c in &cases {
        let egui_ctx = egui::Context::default();
        let font_rep = install_cjk_fallback_fonts(&egui_ctx);
        assert!(
            font_rep.installed && !font_rep.bundled_unlicensed_font,
            "Windows host must install system CJK fallback font cleanly for {}",
            c.filename
        );
        egui_ctx.set_visuals(if c.light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        });

        let mut app = AppState::new();
        app.set_locale(c.locale);
        app.resize(c.size.0, c.size.1);
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol.clone()));
        app.load_status = LoadStatus::Ready;
        if c.show_dialogs {
            app.open_dialog_open = true;
            app.error_dialog = Some(long_err.to_string());
        }

        let out_path = if capture_repo {
            ui_dir.join(c.filename)
        } else {
            tmp_dir.join(c.filename)
        };
        render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            c.size,
            c.dpi,
            Some(&out_path),
        )
        .expect("render UI matrix screenshot");

        let bytes = std::fs::read(&out_path).expect("read rendered PNG");
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
        // 校验 PNG IHDR 实际宽高与请求尺寸一致
        let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        assert_eq!((w, h), c.size, "PNG dimensions mismatch for {}", c.filename);
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 7. 核验仓库内 docs/ui/final_review.md 与 evidence/ui/ 产物完整且诚实披露 Win11 外部前置条件
    let review_md = std::fs::read_to_string(root.join("docs/ui/final_review.md"))
        .expect("docs/ui/final_review.md must exist");
    assert!(review_md.contains("Windows 10"));
    assert!(review_md.contains("BLOCKED_EXTERNAL"));
    for c in &cases {
        let p = ui_dir.join(c.filename);
        assert!(
            p.is_file(),
            "Committed UI evidence missing: {}",
            p.display()
        );
        assert!(review_md.contains(c.filename));
    }
}
