//! Panels — 桌面 UI 面板模块

pub mod console;
pub mod diagnostics;
pub mod file_menu;
pub mod inspector;
pub mod measurement;
pub mod osc;
pub mod rendering;
pub mod selection;
pub mod status;
pub mod structure;
pub mod timeline;
pub mod view;
pub mod volume;

pub use console::MacroConsolePanel;
pub use diagnostics::DeviceDiagnosticsPanel;
pub use file_menu::render_file_menu;
pub use inspector::InspectorPanel;
pub use measurement::{MeasureKind, MeasurementPanel, MeasurementRecord};
pub use osc::{OscPanel, OscPanelState};
pub use rendering::{ColorScheme, RenderPanel};
pub use selection::SelectionPanel;
pub use status::{
    LoadProgress, LoadStage, StatusAlert, StatusAlertKind, StatusBarPanel, StatusSnapshot,
};
pub use structure::{StructureTree, TreeRow};
pub use timeline::{TimelineAction, TimelinePanel};
pub use view::{PBC_NO_AUTO_UNWRAP_NOTE, ViewPanel};
pub use volume::VolumePanel;
