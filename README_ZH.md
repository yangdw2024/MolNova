# MolNova（中文说明）

[![Release](https://img.shields.io/github/v/release/yangdw2024/MolNova?style=flat-square&color=2563eb&label=Release)](https://github.com/yangdw2024/MolNova/releases) [![CI](https://img.shields.io/github/actions/workflow/status/yangdw2024/MolNova/ci.yml?branch=master&style=flat-square&logo=githubactions&logoColor=white&label=CI)](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml) [![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932741.svg)](https://doi.org/10.5281/zenodo.24932741) [![License](https://img.shields.io/github/license/yangdw2024/MolNova?style=flat-square)](LICENSE)

[English README](README.md) · [完整说明书 (TUTORIAL.md)](docs/TUTORIAL.md) · [交互式网页手册](docs/manual.html) · [科学验证报告](docs/VALIDATION.md) · [文档总目录](docs/README.md)

![MolNova Demo](docs/assets/molnova_demo.gif)

![MolNova v4.3.7 Desktop GUI](docs/assets/gui_main_window.png)

| 科学分析面板（OSC 形貌 / 渗流 / MD / 量化） | 全 118 号元素周期表 & 专业色彩定制工作室 |
| :---: | :---: |
| ![MolNova Analysis Tab](docs/assets/gui_analysis_tab.png) | ![MolNova Periodic Table](docs/assets/gui_periodic_table.png) |

**MolNova v4.3.7** 是一款纯原生 Rust（`wgpu` + `egui` + `winit`）打造的 GPU 加速分子、轨迹与体数据桌面可视化软件，零 Python / Conda / Electron 运行时依赖，覆盖 **Windows / Linux (`GLIBC <= 2.28` 超算兼容) / macOS** 三大桌面平台。

## 真实体系渲染与性能实测

以下为本机 **AMD Ryzen 7 9700X / RTX 5060 Ti 16 GB** 实测渲染与 CLI 端到端加载结果：

| 真实体系 | 原子 / 键数 | MolNova 加载（对比 VMD 1.9.3） | 实测渲染截图 |
| :--- | ---: | :--- | :--- |
| **PM6:NFA-C OPV 共混体系** (`.pdb`, 33.3 MB) | 321,554 / 211,079 | **1.60 s**（CLI 全流程）/ **1.70×** 快于 VMD，内存 **-47.3%** | ![](docs/assets/render_opv_321k.png) |
| **NFA-C MD 快照** (`.gro`, 4.77 MB) | 69,110 | **1.28 s**（CLI 全流程）/ **3.28×** 快于 VMD，内存 **-9.9%** | ![](docs/assets/render_nfa_c_69k.png) |
| **TT4F 真实双 Cube ESP 静电势** (WGSL 光追 64 SPP, 600 DPI) | 188 原子 / `179×123×80` 双网格 | **0.90 s**（纯 WGSL `@compute` 解析 BVH + 嵌入式双单位色标棒） | ![](docs/assets/render_tt4f_esp_pathtrace.png) |
| **蛋白质 α-螺旋 / β-折叠** (`.pdb`) | 128 | 毫秒级即时加载 | ![](docs/assets/render_protein_128.png) |

## 快速安装

```bash
# Python / PyPI（自动下载对应平台二进制并校验 SHA256SUMS.txt）
pip install molnova && molnova --self-test && molnova

# Node.js / npm
npx molnova --self-test
npx molnova

# Rust / crates.io
cargo install molnova-app
```

预编译四平台资产（`windows-x86_64`、`linux-x86_64`、`macos-arm64`、`macos-x86_64`）见 [GitHub Releases v4.3.7](https://github.com/yangdw2024/MolNova/releases/tag/v4.3.7)（另附 Homebrew / conda-forge 配方及 JOSS 论文初稿 `paper/paper.md`）。

## 核心亮点

- **7 种实时 GPU 着色风格（含 VMD Tachyon `AoChalky`）+ 通用 WGSL `@compute` 解析 BVH 离线路径追踪器**：支持 Post-SSAO 顺序、2×2 线性预乘 SSAA、McGuire–Bavoil **WBOIT** 顺序无关半透明，以及无 RTX/OptiX 硬件锁定的纯 WGSL 光追（`--pathtrace --spp 64`，柔和面光投影 + 2-Bounce 漫反射 GI + 薄透镜景深 + 透明底零黑边 + 600 DPI 嵌入式 `ab_glyph` 双单位色标棒/比例尺）。
- **多核 `rayon` 并行体数据提取与建键 + 原生 `.cif`/`.mmcif` + 蛋白 `Cartoon` 多图层共绘**：并行 Marching Cubes 网格提取、并行空间哈希 PBC 建键、空间群对称展开与多槽位 `QcVolumeStudio` (`#1..#4`)。
- **内置零依赖 MCP 服务器 (`molnova mcp`) + `MolViewSpec` (`.mvsj`) 导入 + 增强 VMD-Tcl 安全控制流**：支持 6 大科研工具（结构解析、OSC 形貌、轨迹 RMSD/Rg、双 Cube ESP、600 DPI 渲染与三线表导出）、离线 `.mvsj` 声明式场景导入及防死循环 `for`/`foreach`/`if`/`expr` 脚本执行。
- **`ecofig.style.v1` 顶刊图表协议**：一键导出 ACS Bold / Nature Minimal Okabe-Ito 无障碍配色 SVG 及 LaTeX Booktabs / Word 三线表。
- **第一人称探索模式（`Shift + F`）**：`F6`–`F9` 视角预设、可选 `--features gamepad` 手柄支持、PBC 环绕与 **VMD-IMD v2** 实时交互（对接 GROMACS `-imdport`）。
- **Multiwfn 隔离沙箱与异步联动**：自动传递 `Multiwfnpath` / `settings.ini`，RAII 自动回收子进程与临时目录，带 `2026+` 菜单契约告警。
- **原生 `molnova.scene.v1` 全生态跨仓契约 + DynaMol `.dmtj` v1/v2 轨迹流式解码**：一键支持 GUI 首帧零闪烁预加载与 600 DPI 透明底 SSAO 出版级 PNG (`pHYs`) / 无损 TIFF 批渲染（兼容 `WaveCraft` 双 Cube ESP/IGMH、`DynaMol`、`MolForge` 与 `GROMACS-Studio`）。
- **统一 17 格式导出（含反向导出 `molnova.scene.v1`）+ 离线单文件交互 3D HTML**（零外链、严格 CSP、防 XSS）。
- **全工作区零生产 `.unwrap()`、多编码自动解码、有界读取与奇异晶胞护栏**。
- **可验证科学套件**：`python -m unittest discover -s tests/scientific_validation -p "test_*.py" -v`（已接入 GitHub Actions CI）。

## 许可证

MIT License — 详见 [LICENSE](LICENSE)。
