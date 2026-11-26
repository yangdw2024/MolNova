# MolNova UI Accessibility, Layout & Shortcut Conflict QA Matrix (P3-14)

## 1. Resolution & DPI Verification Matrix

| Case ID | Logical / Physical Resolution | DPI Scale | Central Viewport Requirement | Critical Dialogs Verified | Status |
| :--- | :--- | :---: | :--- | :--- | :---: |
| `M1_MIN_1024x720` | `1024 × 720` | `100%` (`1.0`) | Positive central 3D viewport (`width >= 400 px`) | Open File Dialog, Error Dialog, Large File Cache Notice | PASS |
| `M2_LAPTOP_1440x900_125` | `1440 × 900` | `125%` (`1.25`) | No widget overlap, toolbar buttons concise | Open File Dialog, Error Dialog, Soft-Delete Confirmation | PASS |
| `M3_FHD_1920x1080_100` | `1920 × 1080` | `100%` (`1.0`) | Full side docks + inspector + status bar | All dialogs centered & confirm buttons fully inside screen rect | PASS |
| `M4_HIDPI_1920x1080_200` | `1920 × 1080` (`960 × 540` logical) | `200%` (`2.0`) | Scrollable side panels, zero clipped buttons | All dialogs centered & operable without clipping | PASS |

## 2. Accessibility & Non-Hue Status Encoding
- **Never Hue-Only**: Every status badge and diagnostic alert pairs color with an explicit symbolic/textual identifier:
  - Status Alerts: `[NO_GPU]`, `[LOW_MEM]`, `[NO_BONDS]`, `[PROXY_VIEW]`
  - File Load Errors: `⚠` symbol + localized text prefix (`错误：` / `Error:`) + path-preserving multi-line wrap
  - GPU Compatibility Tier: explicit `TIER 1` / `TIER 2` / `TIER 3` text labels
  - Structure Tree & Measurements: explicit fold arrows (`▶` / `▼`), units (`Å` / `°`), and `[PBC:ON]` / `[PBC:OFF]` tags
- **Keyboard Navigation & Tooltips**:
  - Top menu bar, toolbar, panels, and dialogs support Tab focus traversal and hover tooltips (e.g., full path tooltips on Recent Files).
  - Text fields claim `egui_wants_keyboard_input()` and suppress all 3D viewport shortcuts (`R`, `T`, `S`, `P`, `=`, `F`, `F11`, `Space`).

## 3. Shortcut Conflict & Pointer Isolation Matrix

| Input Context | Key / Pointer Event | Expected Behavior | Conflict Guard |
| :--- | :--- | :--- | :--- |
| 3D Viewport Active | `R` / `T` / `S` / `P` | Switch `ToolMode` (`Rotate`/`Translate`/`Scale`/`Pick`) | Cancels any pending box-select anchor on toggle |
| 3D Viewport Active | `=` / `F` / `F11` / `Ctrl+O` | Reset View / Fit Bounds / Toggle Fullscreen / Open File | Non-conflicting modifier separation |
| 3D Viewport Active | `Space` hold + Left Drag | Temporary Hand Pan | Restores prior tool on release |
| Text Input Focused | `R`, `T`, `S`, `P`, `=`, `F`, `F11`, `Space` | Routed to `InputTarget::UiText` only | 3D camera strictly unchanged |
| Pointer Over Dock / Scroll Area | Left/Middle/Right Drag & Scroll | Routed to `InputTarget::UiPanel` only | 3D camera & picking strictly unaffected |
