# Window State & GPU Resource Lifecycle Stress Report (`tests/stress/gui_recovery.md`, P7-03)

## 1. Automated Stress Coverage (`verify_p7_03`)

Implemented in `crates/molnova-render/src/context.rs` (`verify_p7_03_100x_resize_minimize_dpi_switch_and_device_lost_recovery`):

- **120× High-Frequency Window / DPI / Representation Cycles**:
  - Rapidly alternates viewport resolutions (`1024×768`, `1280×720`, `1440×900`, `1920×1080`, `1600×900`) and minimized `0×0` states (`>= 100` resize events, `>= 20` minimize events).
  - Rapidly alternates DPI scale factors (`100% / 1.0`, `125% / 1.25`, `150% / 1.5`, `200% / 2.0`), verifying clamping on invalid `NaN` / negative / extreme DPI inputs.
  - Alternates rendering representations (`BallStick`, `SpaceFill`/`Vdw`, `Lines`, `Points`) and executes live GPU offscreen renders across cycles without crashes, validation errors, or depth-target size desync.
- **GPU Device Lost (Windows TDR) Recovery**:
  - Invokes `RenderContext::handle_device_lost(...)`, confirming:
    1. Any existing `wgpu::Surface` & `SurfaceConfiguration` are immediately cleared (`None`, zero dangling surfaces).
    2. Driver error is recorded in `RenderContext::lifecycle_log.driver_errors`.
    3. Device cleanly re-probes and transitions to `DeviceHealth::FallbackDegraded`, able to re-upload `GpuScene` and render a valid recovery frame.

## 2. Hardware Matrix & Honest External Boundaries

| Environment | Status | Evidence / Notes |
| :--- | :--- | :--- |
| Windows 11 + NVIDIA GeForce RTX 5060 Ti (Vulkan / DX12) | **PASS** | Executed directly in `verify_p7_03` (`run-0001.stdout`) |
| Windows 10 Physical Machine | **BLOCKED_HARDWARE** | Not physically attached to this build host; requires dedicated Win10 test machine before signing Win10 hardware certification |
| Low-End Integrated GPU (Intel UHD / AMD Vega iGPU) & Dual Physical Monitor Hot-Unplug | **BLOCKED_HARDWARE** | Single discrete RTX 5060 Ti present on this host; DPI scaling (`100%/125%/200%`) and Device Lost state transitions are verified programmatically, while physical multi-monitor hot-unplug requires multi-display lab hardware |

## 3. Reproducible Command

```powershell
cargo test -p molnova-render --lib verify_p7_03 -- --nocapture
```
