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
