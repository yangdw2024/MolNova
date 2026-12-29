//! Commands — 统一命令分发、Undoable Action 队列与活动日志（P3-01 契约）
//!
//! - 显式状态机：`AppStateKind::{NoFile, Loading, Ready, Error}`
//! - 强类型命令：`Command`
//! - 可撤销动作栈：`UndoableAction` + `Undo`/`Redo`
//! - 结构化活动日志：`ActivityLogEntry`

use crate::state::{DisplayMode, LoadStatus};
use molnova_core::atom::AtomId;
use molnova_core::selection::SelectionSet;
use molnova_render::camera::Camera;
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

/// 应用主生命周期状态（P3-01 契约枚举）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppStateKind {
    NoFile,
    Loading,
    Ready,
    Error,
}

impl From<&LoadStatus> for AppStateKind {
    fn from(status: &LoadStatus) -> Self {
        match status {
            LoadStatus::Empty => AppStateKind::NoFile,
            LoadStatus::Loading { .. } => AppStateKind::Loading,
            LoadStatus::Ready => AppStateKind::Ready,
            LoadStatus::Error(_) => AppStateKind::Error,
        }
    }
}

/// 强类型应用命令（所有 UI/菜单/快捷键/工具栏统一经此分发）
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    OpenFile(PathBuf),
    CancelLoad,
    CloseScene,
    ResetView,
    FitBounds,
    SetDisplayMode(DisplayMode),
    SelectAtom(usize),
    ClearSelection,
    HideSelected,
    UnhideAll,
    IsolateSelected,
    /// 请求软删除选中原子（默认需要一次用户确认，绝不静默删除）
    RequestSoftDelete,
    /// 用户确认后执行非破坏性软删除（可撤销，不重排 AtomId）
    ConfirmSoftDelete,
    /// 取消待确认的软删除对话框
    CancelPendingDelete,
    ToggleSsao(bool),
    /// P5-04 时间轴播放/暂停/跳转/循环/速率/取消命令
    TimelinePlay,
    TimelinePause,
    TimelineSeek(usize),
    TimelineSetLoop(bool),
    TimelineSetSpeed(f32),
    TimelineCancelPending,
    Undo,
    Redo,
}

/// 可撤销动作记录
#[derive(Debug, Clone)]
pub enum UndoableAction {
    DisplayModeChanged {
        before: DisplayMode,
        after: DisplayMode,
    },
    SelectionChanged {
        before: SelectionSet,
        after: SelectionSet,
    },
    VisibilityChanged {
        before_hidden: BTreeSet<AtomId>,
        after_hidden: BTreeSet<AtomId>,
        before_soft_deleted: BTreeSet<AtomId>,
        after_soft_deleted: BTreeSet<AtomId>,
    },
    CameraChanged {
        before: Camera,
        after: Camera,
    },
    SsaoToggled {
        before: bool,
        after: bool,
    },
    LayersChanged {
        before_enabled: bool,
        after_enabled: bool,
        before: Vec<crate::layers::VisualLayer>,
        after: Vec<crate::layers::VisualLayer>,
    },
    StyleChanged {
        before_palette: molnova_render::colors::ColorPalette,
        after_palette: molnova_render::colors::ColorPalette,
        before_shading: molnova_render::renderer::ShadingStyle,
        after_shading: molnova_render::renderer::ShadingStyle,
    },
    IsosurfaceChanged {
        slot_index: usize,
        before_iso: f32,
        after_iso: f32,
        before_color_min: f32,
        after_color_min: f32,
        before_color_max: f32,
        after_color_max: f32,
        before_colormap: molnova_render::volume::SurfaceColorMap,
        after_colormap: molnova_render::volume::SurfaceColorMap,
    },
    MeasurementsChanged {
        before: Vec<crate::panels::measurement::MeasurementRecord>,
        after: Vec<crate::panels::measurement::MeasurementRecord>,
    },
}

/// 命令执行结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub command_name: &'static str,
    pub applied: bool,
    pub state_before: AppStateKind,
    pub state_after: AppStateKind,
    pub detail: String,
}

/// 活动日志条目
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityLogEntry {
    pub seq: u64,
    pub command: String,
    pub state_before: AppStateKind,
    pub state_after: AppStateKind,
    pub detail: String,
}

/// 统一命令队列、可撤销栈与活动日志
#[derive(Debug, Clone, Default)]
pub struct CommandDispatcher {
    pub pending: VecDeque<Command>,
    pub undo_stack: Vec<UndoableAction>,
    pub redo_stack: Vec<UndoableAction>,
    pub activity_log: Vec<ActivityLogEntry>,
    next_seq: u64,
}

impl CommandDispatcher {
    pub const MAX_UNDO_DEPTH: usize = 128;
    pub const MAX_LOG_ENTRIES: usize = 512;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, cmd: Command) {
        self.pending.push_back(cmd);
    }

    pub fn pop_pending(&mut self) -> Option<Command> {
        self.pending.pop_front()
    }

    pub fn push_undoable(&mut self, action: UndoableAction) {
        if self.undo_stack.len() >= Self::MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(action);
        self.redo_stack.clear();
    }

    pub fn record_activity(
        &mut self,
        command: impl Into<String>,
        state_before: AppStateKind,
        state_after: AppStateKind,
        detail: impl Into<String>,
    ) {
        self.next_seq += 1;
        if self.activity_log.len() >= Self::MAX_LOG_ENTRIES {
            self.activity_log.remove(0);
        }
        self.activity_log.push(ActivityLogEntry {
            seq: self.next_seq,
            command: command.into(),
            state_before,
            state_after,
            detail: detail.into(),
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}
