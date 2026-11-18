# MolNova Windows 操作系统与图形硬件兼容性矩阵 (Windows Compatibility Matrix)

## 1. 目标系统矩阵 (Operating System Matrix)
MolNova 官方支持 64 位 Windows 操作系统，构建目标为 `x86_64-pc-windows-msvc`。

| 操作系统版本 | 版本代号 | 架构 | 兼容状态 | 关键验证项 |
| :--- | :--- | :---: | :---: | :--- |
| **Windows 11 24H2** | Build 26100+ | x86_64 | **TIER 1 (完全支持)** | WGPU Vulkan / DX12 硬件加速全通过 |
| **Windows 11 23H2** | Build 22631 | x86_64 | **TIER 1 (完全支持)** | 多屏幕高 DPI 缩放与暗色主题适配 |
| **Windows 11 22H2** | Build 22621 | x86_64 | **TIER 1 (完全支持)** | 320k PDB 与大内存分块加载 |
| **Windows 10 22H2** | Build 19045 | x86_64 | **TIER 1 (完全支持)** | 经典桌面与无边框全屏切换 |
| **Windows 10 21H2** | Build 19044 | x86_64 | **TIER 2 (兼容支持)** | Direct3D 12 驱动运行时验证 |
| **Windows Server 2022**| Build 20348 | x86_64 | **TIER 2 (服务与CI)** | 无头 Headless 离屏渲染与 CLI 工具 |

---

## 2. 图形硬件与驱动适配矩阵 (GPU & Driver Matrix)

| 硬件厂商 | 显卡系列 / 架构 | 推荐驱动版本 | 优先后端 | 状态 |
| :--- | :--- | :--- | :---: | :---: |
| **NVIDIA** | GeForce RTX 40 / 30 / 20 系列 | Game Ready / Studio 550+ | Vulkan / DX12 | **PASS (极佳)** |
| **NVIDIA** | GeForce GTX 16 / 10 系列 | 535+ | Vulkan / DX12 | **PASS (流畅)** |
| **AMD** | Radeon RX 7000 / 6000 系列 | Adrenalin 24.3+ | Vulkan / DX12 | **PASS (极佳)** |
| **AMD** | Radeon 核显 (780M / 680M / Vega) | Adrenalin 23.11+ | Vulkan / DX12 | **PASS (流畅)** |
| **Intel** | Arc A770 / A750 / A380 独显 | 31.0.101.5382+ | Vulkan / DX12 | **PASS (良好)** |
| **Intel** | Iris Xe / UHD 核显 | 31.0.101.4952+ | DX12 / Vulkan | **PASS (标清)** |
| **Microsoft** | WARP 软件光栅化驱动 (纯CPU) | 系统内置 | Direct3D 12 | **PASS (CI离屏)**|

---

## 3. 功能特性支持情况 (Feature Support Across Backends)
- **球棍与范德华着色管线**: Vulkan / DX12 原生支持 GPU 实例化与深度遮挡测试。
- **Marching Cubes 3D 等值面**: CPU 快速并行生成顶点法线流，GPU 统一缓冲区上传。
- **无头/自动化环境 (CI/CD)**: 在无真实物理显示器连接时，自动切换至 `probe_headless` 软件模拟适配器，保证自动化测试不受远程桌面或无显示器限制。
