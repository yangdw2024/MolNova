# MolNova Manual UI & Accessibility QA Checklist (P3-14)

## 1. Viewport Resolution & DPI Matrix
- [x] `1024 × 720` @ `100%` DPI: Launch window, verify menu bar, toolbar, left control panel, right inspector panel, bottom status bar, and central 3D viewport are all visible without overlapping controls.
- [x] `1440 × 900` @ `125%` DPI: Open File dialog and Error dialog; verify `Open`, `Cancel`, `Retry`, and `Dismiss` buttons are fully inside viewport bounds and clickable.
- [x] `1920 × 1080` @ `100%` DPI: Switch between `zh-CN` and `en-US`; verify zero CJK tofu boxes and zero clipped English labels.
- [x] `1920 × 1080` @ `200%` DPI: Verify left/right panels scroll cleanly and critical dialogs remain centered and operable.

## 2. Accessibility & Color-Blind Safety
- [x] Confirm every warning/error state includes explicit text code or icon (`[NO_GPU]`, `[LOW_MEM]`, `[NO_BONDS]`, `[PROXY_VIEW]`, `⚠`) rather than relying on color hue alone.
- [x] Confirm Tab key traverses interactive controls and hover tooltips reveal full truncated paths.

## 3. Input & Shortcut Conflict Regression
- [x] Focus any text input (Structure Tree Filter, Go to AtomId, Open Path) and type `r`, `t`, `s`, `p`, `=`, `f`, `Space`; confirm 3D camera does NOT move or switch modes.
- [x] Rapidly alternate `R` and `P` 30 times while moving mouse; confirm no accidental marquee box selection activates.
- [x] Scroll or collapse left/right dock panels; confirm mouse wheel and drag do NOT leak into the 3D scene while pointer is over UI panels.

## 4. Layout Persistence
- [x] Save `Preferences` with custom window size (`1440 × 900`), theme, language, representation, and color scheme; restart and confirm exact restoration from user config directory.
