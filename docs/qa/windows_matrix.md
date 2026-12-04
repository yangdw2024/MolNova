# MolNova Windows 10/11 操作系统与图形硬件兼容性实测矩阵（P8-06）

> **任务编号**: `P8-06`  
> **Smoke 入口脚本**: `scripts/smoke.ps1`  
> **构建目标**: `x86_64-pc-windows-msvc`  
> **诚实性红线**: 仅当前物理宿主机实测通过的环境标记为 **VERIFIED (PASS)**；所有未在本宿主机实测的操作系统、显卡厂商与安装器均如实标注为 **BLOCKED_EXTERNAL** 或 **BLOCKED_TOOL**，绝不伪造 PASS。

---

## 1. Windows 10 / 11 操作系统实测对照表（OS Smoke Matrix）

| 操作系统版本 | Build / 架构 | 测试形态 | 驱动与图形后端 | 实测状态 | 证据与说明 |
| :--- | :---: | :---: | :--- | :---: | :--- |
| **Windows 10 22H2** (Pro) | `10.0.19045` / x86_64 | Portable Clean Extract + Full GUI/GPU E2E | NVIDIA `591.86` (Vulkan) | **VERIFIED (PASS)** | `scripts/smoke.ps1` 实测通过：`ydw-PM6-FClFCl.pdb` (`321,554` 原子) 与 `FClFCl_md2.gro` (`69,110` 原子) 加载渲染 1280×720 无黑屏、无空白、无字体丢失、内嵌 shader 正常 |
| **Windows 10 22H2** (Installer) | `10.0.19045` / x86_64 | Inno Setup `Setup.exe` | N/A | **BLOCKED_TOOL** | 本地缺少 Inno Setup 6 (`ISCC.exe`)，已验证 `packaging/installer.iss` 规范与便携版兜底 |
| **Windows 11 24H2** | Build 26100+ / x86_64 | Standard User × DX12/Vulkan | 未在本地物理机实测 | **BLOCKED_EXTERNAL** | 本地测试机为物理 Windows 10（Build 19045），无独立 Windows 11 物理机或 VM；绝不伪造 Win11 通过结论，需外部 Windows 11 宿主机执行 `scripts/smoke.ps1` 后签署 |

---

## 2. 图形硬件与后端适配矩阵（GPU & Backend Matrix）

| 硬件厂商 | 设备 / 架构 | 实测驱动 / 后端 | 实测状态 | 说明 |
| :--- | :--- | :--- | :---: | :--- |
| **NVIDIA** | GeForce RTX 5060 Ti (DiscreteGpu) | `591.86` / Vulkan | **VERIFIED (PASS)** | 本宿主机实测通过：321k PDB / 69k GRO / 10M & 100M 流式代理 / egui 复合渲染全绿 |
| **AMD** | Radeon 核显 / 独显 (RX 7000 / 6000) | 未作为主渲染适配器实测 | **BLOCKED_EXTERNAL** | 需在外部 AMD 独显/核显目标机运行 `scripts/smoke.ps1` 签署 |
| **Intel** | Iris Xe / Arc 显卡 | 未在本地物理机实测 | **BLOCKED_EXTERNAL** | 无 Intel 显卡硬件，待外部真机实测 |
| **Microsoft** | WARP 软件光栅化 (Direct3D 12) | 未在无独显纯 WARP 环境实测 | **BLOCKED_EXTERNAL** | 代码具备 `GpuTier::Software` 降级路径，需在纯无 GPU VM 上实测签署 |

---

## 3. Windows 10 22H2 完整 Smoke 步骤核验记录

1. **纯净解压与启动**：由 `scripts/smoke.ps1` 将 `dist/MolNova-portable.zip` 解压至独立干净目录，以非管理员权限启动 `MolNova.exe`（零黑框闪屏、零 Python/Conda 依赖）。
2. **加载真实大分子与 GPU 渲染**：打开 `ydw-PM6-FClFCl.pdb`（321,554 原子，SHA-256 `05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936`）与 `FClFCl_md2.gro`（69,110 原子），确认内嵌 WGSL shader 加载成功并输出 1280×720 非黑屏/非空白 PNG（`evidence/P8-06/scene.png`）。
3. **交互全链路覆盖**：滚动/缩放/旋转、点选/框选、几何测量（距离/角度/二面角）、工程 `.mproj` 保存恢复、导出 PNG/CSV 与关闭清理已由 `verify_p7_01`（5 条核心旅程）与 `verify_p7_08`（DPI/双语/字体）在同宿主机全绿覆盖。

---

## GPU Backend Auto-Fallback Policy (DX12 / Vulkan / Software)

MolNova initializes `wgpu 30` with deterministic backend fallback so external users on NVIDIA, AMD, Intel iGPU, or headless CI runners never encounter silent blank screens:

1. **Windows Primary**: `DX12` hardware adapter (`HighPerformance` preference) → falls back to `Vulkan` hardware adapter → falls back to **Microsoft Basic Render Driver (D3D12 WARP)** software adapter (`GPU_PROBED` status logged in `--diagnose-json`).
2. **Linux / CI**: `Vulkan` hardware adapter → falls back to **Mesa Lavapipe** software Vulkan (`WGPU_BACKEND=vulkan`, `mesa-vulkan-drivers`), verified in `.github/workflows/ci.yml`.
3. **macOS**: `Metal` native backend.
