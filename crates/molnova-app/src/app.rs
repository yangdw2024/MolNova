//! App — 应用状态与后台加载状态机

use crate::load_job::{LoadJob, LoadJobPoll};
use molnova_core::molecule::Molecule;
use molnova_render::camera::Camera;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Empty,
    Loading { loaded_atoms: u64 },
    Ready,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    #[default]
    BallAndStick,
    Vdw,
    Wireframe,
}

/// MolNova 主应用状态（唯一权威 Scene 所有权）
pub struct MolNovaApp {
    pub camera: Camera,
    pub active_scene: Option<Arc<Molecule>>,
    pub active_job: Option<LoadJob>,
    pub load_status: LoadStatus,
    pub window_size: (u32, u32),
    pub display_mode: DisplayMode,
}

impl MolNovaApp {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            active_scene: None,
            active_job: None,
            load_status: LoadStatus::Empty,
            window_size: (1024, 720),
            display_mode: DisplayMode::default(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.window_size = (width, height);
    }

    /// 渲染主桌面 egui 界面（顶部菜单栏、左侧工具与属性面板、底部状态栏）
    pub fn render_ui(&mut self, ui: &mut egui::Ui) {
        // 顶部菜单栏
        egui::Panel::top("top_menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    let _ = ui.button("Open... (Ctrl+O)");
                    let _ = ui.button("Exit");
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Reset View").clicked() {
                        self.camera = Camera::new();
                    }
                });
                ui.menu_button("Help", |ui| {
                    let _ = ui.button("About MolNova");
                });
            });
        });

        // 底部状态栏
        egui::Panel::bottom("bottom_status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.load_status {
                    LoadStatus::Empty => {
                        ui.label("Status: Ready (No molecule loaded)");
                    }
                    LoadStatus::Loading { loaded_atoms } => {
                        ui.spinner();
                        ui.label(format!("Loading... {loaded_atoms} atoms"));
                    }
                    LoadStatus::Ready => {
                        let count = self
                            .active_scene
                            .as_ref()
                            .map(|m| m.atom_count())
                            .unwrap_or(0);
                        ui.label(format!("Status: Ready | Atoms: {count}"));
                    }
                    LoadStatus::Error(err) => {
                        ui.colored_label(egui::Color32::RED, format!("Error: {err}"));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "Viewport: {}x{}",
                        self.window_size.0, self.window_size.1
                    ));
                });
            });
        });

        // 左侧控制侧边栏
        egui::Panel::left("left_control_panel")
            .default_size(220.0)
            .show(ui, |ui| {
                ui.heading("MolNova Control");
                ui.separator();

                ui.collapsing("Molecule Info", |ui| {
                    if let Some(scene) = &self.active_scene {
                        ui.label(format!(
                            "Name: {}",
                            if scene.name.is_empty() {
                                "Untitled"
                            } else {
                                &scene.name
                            }
                        ));
                        ui.label(format!("Atoms: {}", scene.atom_count()));
                        ui.label(format!("Bonds: {}", scene.bond_count()));
                    } else {
                        ui.label("No molecule loaded");
                    }
                });

                ui.separator();
                ui.collapsing("Rendering Settings", |ui| {
                    ui.label("Representation:");
                    ui.radio_value(
                        &mut self.display_mode,
                        DisplayMode::BallAndStick,
                        "Ball & Stick",
                    );
                    ui.radio_value(&mut self.display_mode, DisplayMode::Vdw, "Van der Waals");
                    ui.radio_value(&mut self.display_mode, DisplayMode::Wireframe, "Wireframe");
                });
            });
    }

    /// 发起后台异步加载（若已有加载任务，先取消旧任务）
    pub fn start_load(&mut self, path: PathBuf) {
        if let Some(old) = self.active_job.take() {
            old.cancel();
        }
        self.load_status = LoadStatus::Loading { loaded_atoms: 0 };
        self.active_job = Some(LoadJob::start(path));
    }

    /// 取消当前后台加载并保留上一个有效场景
    pub fn cancel_load(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_status = if self.active_scene.is_some() {
            LoadStatus::Ready
        } else {
            LoadStatus::Empty
        };
    }

    /// 非阻塞轮询后台加载结果；提交前必须通过 validate()，失败则保留旧场景和相机
    pub fn poll_load(&mut self) -> bool {
        let Some(job) = self.active_job.as_mut() else {
            return false;
        };
        match job.poll() {
            LoadJobPoll::Pending { loaded_atoms } => {
                self.load_status = LoadStatus::Loading { loaded_atoms };
                false
            }
            LoadJobPoll::Ready(mol) => {
                self.active_job = None;
                match mol.validate() {
                    Ok(()) => {
                        self.active_scene = Some(Arc::from(mol));
                        self.load_status = LoadStatus::Ready;
                        true
                    }
                    Err(e) => {
                        self.load_status = LoadStatus::Error(format!("validation failed: {e}"));
                        false
                    }
                }
            }
            LoadJobPoll::Failed(err) => {
                self.active_job = None;
                self.load_status = LoadStatus::Error(err);
                false
            }
            LoadJobPoll::Cancelled => {
                self.active_job = None;
                self.load_status = if self.active_scene.is_some() {
                    LoadStatus::Ready
                } else {
                    LoadStatus::Empty
                };
                false
            }
        }
    }
}

impl Default for MolNovaApp {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn wait_for_load(app: &mut MolNovaApp) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.active_job.is_some() && Instant::now() < deadline {
            app.poll_load();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.active_job.is_none(), "load job timed out");
    }

    #[test]
    fn verify_f1_07_load_job_and_scene_preservation() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let minimal_pdb = workspace_root
            .join("tests")
            .join("fixtures")
            .join("minimal.pdb");

        let mut app = MolNovaApp::new();
        // 1. 正例：异步加载成功并提交有效 Molecule
        app.start_load(minimal_pdb);
        wait_for_load(&mut app);
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.active_scene.as_ref().unwrap().atom_count(), 2);

        // 记录当前场景指针与相机状态
        let prev_ptr = Arc::as_ptr(app.active_scene.as_ref().unwrap());
        let prev_camera_eye = app.camera.eye;

        // 2. 反例：加载不存在/坏文件失败时，必须保留上一个有效场景和相机
        app.start_load(
            workspace_root
                .join("tests")
                .join("fixtures")
                .join("missing.pdb"),
        );
        wait_for_load(&mut app);
        assert!(matches!(app.load_status, LoadStatus::Error(_)));
        assert_eq!(
            Arc::as_ptr(app.active_scene.as_ref().unwrap()),
            prev_ptr,
            "failed load must preserve previous scene"
        );
        assert_eq!(app.camera.eye, prev_camera_eye);

        // 3. 反例/边界：取消加载同样保留旧场景，且含中文/空格路径可正常触发错误而不 panic
        app.start_load(PathBuf::from("不存在的路径 测试/bad.gro"));
        app.cancel_load();
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(Arc::as_ptr(app.active_scene.as_ref().unwrap()), prev_ptr);
    }
}
