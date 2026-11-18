//! Render Panel — 渲染模式与着色方案控制面板
//!
//! 满足 F4-02 规范契约：
//! - `RenderPanel::ui`
//! - 切换绘图模式与颜色 Scheme 后返回变更标记，驱动 GPU 场景重新上传/同步

use molnova_render::renderer::RepresentationMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    #[default]
    Cpk,
    Chain,
    Residue,
    Uniform,
}

#[derive(Debug, Default)]
pub struct RenderPanel {
    pub representation: RepresentationMode,
    pub color_scheme: ColorScheme,
    pub radius_scale: f32,
}

impl RenderPanel {
    pub fn new() -> Self {
        Self {
            representation: RepresentationMode::BallStick,
            color_scheme: ColorScheme::Cpk,
            radius_scale: 1.0,
        }
    }

    /// 渲染绘图模式与颜色 Scheme 面板（F4-02 契约方法）
    ///
    /// 若参数发生变化，返回 `true` 以通知主循环同步更新 GPU 缓冲区与 Uniforms
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.collapsing("Representation & Color", |ui| {
            ui.label("Representation:");
            let prev_rep = self.representation;
            ui.radio_value(
                &mut self.representation,
                RepresentationMode::Points,
                "Points",
            );
            ui.radio_value(&mut self.representation, RepresentationMode::Vdw, "VDW");
            ui.radio_value(&mut self.representation, RepresentationMode::Line, "Line");
            ui.radio_value(
                &mut self.representation,
                RepresentationMode::BallStick,
                "Ball & Stick",
            );
            if self.representation != prev_rep {
                changed = true;
            }

            ui.separator();
            ui.label("Color Scheme:");
            let prev_col = self.color_scheme;
            ui.radio_value(&mut self.color_scheme, ColorScheme::Cpk, "CPK (Element)");
            ui.radio_value(&mut self.color_scheme, ColorScheme::Chain, "By Chain");
            ui.radio_value(&mut self.color_scheme, ColorScheme::Residue, "By Residue");
            ui.radio_value(&mut self.color_scheme, ColorScheme::Uniform, "Uniform");
            if self.color_scheme != prev_col {
                changed = true;
            }
        });
        changed
    }
}
