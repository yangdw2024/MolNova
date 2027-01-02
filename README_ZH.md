<div align="center">

<img src="./docs/assets/icon.svg" width="84" height="84" alt="MolNova 图标" />

# MolNova

**仅 `5.90 MB` 的纯原生 Rust（`wgpu` + `egui` + `WGSL`）GPU 分子、轨迹与体数据桌面可视化引擎 — 零 Python / Conda / Electron 运行时，通用 GPU 直出 600 DPI 离线路径追踪。**

[![CI](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml/badge.svg)](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/yangdw2024/MolNova?color=0ea5e9&label=Release)](https://github.com/yangdw2024/MolNova/releases)
[![PyPI](https://img.shields.io/pypi/v/molnova?color=2563eb&label=PyPI)](https://pypi.org/project/molnova/)
[![npm](https://img.shields.io/npm/v/molnova?color=dc2626&label=npm)](https://www.npmjs.com/package/molnova)
[![Crates.io](https://img.shields.io/crates/v/molnova?color=d97706&label=crates.io)](https://crates.io/crates/molnova)
[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932741.svg)](https://doi.org/10.5281/zenodo.24932741)
[![License](https://img.shields.io/badge/License-MIT-10b981.svg)](./LICENSE)

<p>
  <a href="https://yangdw2024.github.io/MolNova/">官方门户</a> ·
  <a href="https://yangdw2024.github.io/MolNova/manual.html">交互式手册</a> ·
  <a href="./docs/TUTORIAL.md">中文教程</a> ·
  <a href="./docs/VALIDATION.md">科学验证报告</a> ·
  <a href="./paper/paper.md">JOSS 论文初稿</a> ·
  <a href="./CHANGELOG.md">更新日志</a>
</p>

<p><a href="./README.md">English</a> · <strong>简体中文</strong></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-light.svg" />
  <img src="./docs/assets/hero-light.svg" width="900" alt="MolNova 架构总览：纯 Rust wgpu + WGSL 核心驱动桌面 GUI、无头 CLI、PyPI/npm 启动器与 MCP 服务器" />
</picture>

</div>

> **科学严谨性披露（`v4.3.7`）**：二级结构支持 PDB `HELIX`/`SHEET` 注释、标准 **Kabsch–Sander DSSP**（`is_dssp = true`）及显式骨架启发式（`is_dssp = false`）；界面埋藏面积同时提供确定性 **Shrake–Rupley SASA**（`is_heuristic_proxy = false`）与体素代理指标（`is_heuristic_proxy = true`）；WGSL 离线路径追踪采用软 Beer–Lambert 彩色透射近似（不含 Snell 折射与焦散）；超过 `250k` 可见实例预算的超大场景会显式提示 `PROXY_VIEW` LOD。详见 [`docs/VALIDATION.md`](./docs/VALIDATION.md)。

---

## 30 秒快速安装与启动

```bash
# 推荐：PyPI 自动下载对应平台二进制并校验 SHA256SUMS.txt
pip install -U molnova && molnova --self-test && molnova

# Node.js 零安装直启
npx molnova

# 源码编译（crates.io 当前为 v4.3.6，最新源码标签为 v4.3.7）
cargo install --git https://github.com/yangdw2024/MolNova --tag v4.3.7 molnova-app
```

### 四平台预编译资产（`v4.3.7`）

| 平台 | 压缩包 | 体积 | 架构与后端说明 |
| :--- | :--- | ---: | --- |
| **Windows x64** | [`MolNova-v4.3.7-windows-x86_64.zip`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-windows-x86_64.zip) | **5.90 MB** | 便携版 GUI + CLI（`DX12` / `Vulkan`） |
| **Linux x64** | [`MolNova-v4.3.7-linux-x86_64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-linux-x86_64.tar.gz) | **7.24 MB** | `manylinux_2_28`（兼容高校超算 `GLIBC <= 2.28`） |
| **macOS arm64** | [`MolNova-v4.3.7-macos-arm64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-macos-arm64.tar.gz) | **5.24 MB** | Apple Silicon（`Metal`） |
| **macOS x64** | [`MolNova-v4.3.7-macos-x86_64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-macos-x86_64.tar.gz) | **5.91 MB** | Intel macOS（`Metal`） |
| **SHA-256 校验** | [`SHA256SUMS.txt`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/SHA256SUMS.txt) | — | 全平台校验清单 |

---

## 实机演示与真实 GPU 渲染图库

![MolNova Demo](docs/assets/molnova_demo.gif)

![MolNova 桌面主界面](docs/assets/gui_main_window.png)

| PM6:NFA-C OPV 共混体系 (`321,554` 原子) | TT4F 双 Cube ESP（WGSL 光追 64 SPP, 600 DPI） | 蛋白质 α-螺旋 / β-折叠 (`128` 原子) |
| :---: | :---: | :---: |
| ![OPV 321k](docs/assets/render_opv_321k.png) | ![TT4F ESP Path Trace](docs/assets/render_tt4f_esp_pathtrace.png) | ![Protein 128](docs/assets/render_protein_128.png) |

| 科学分析工作台（形貌 / 渗流 / MD / 量化） | 全 118 号元素周期表 & 色彩定制工作室 | NFA-C MD 快照 (`69,110` 原子) |
| :---: | :---: | :---: |
| ![Analysis Tab](docs/assets/gui_analysis_tab.png) | ![Periodic Table](docs/assets/gui_periodic_table.png) | ![NFA-C 69k](docs/assets/render_nfa_c_69k.png) |

---

## 大体系加载与内存实测（对比 VMD 1.9.3）

测试平台：**AMD Ryzen 7 9700X, 32 GB DDR5, RTX 5060 Ti 16 GB, Windows 10 x64 DX12**，复现脚本 `scripts/reproduce_benchmarks.py`。

<p align="center">
  <img src="./docs/assets/bench_vmd_comparison.svg" width="900" alt="MolNova 对比 VMD 1.9.3 加载耗时与峰值内存基准图" />
</p>

| 真实体系 | 原子数 | MolNova (`--scene-json`) | VMD 1.9.3 (`-dispdev text`) | 耗时比 | MolNova 峰值 RSS | VMD 峰值 RSS |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **PM6:NFA-C OPV 共混（PDB, 33.3 MB）** | **321,554** | **1,913.2 ms** | 3,246.9 ms | **1.70×** | **255.3 MB** | 484.6 MB（**-47.3%**） |
| **NFA-C MD 快照（GRO, 4.77 MB）** | **69,110** | **692.2 ms** | 2,269.6 ms | **3.28×** | **165.3 MB** | 183.5 MB（**-9.9%**） |

> **口径透明说明**：基准脚本中 MolNova 执行 `--open --scene-json`（仅解析与元数据，不含 GPU 上传/渲染），VMD 执行 `-dispdev text -e`（包含 Tcl 解释器冷启动）；RSS 采用 `15 ms` 轮询采样。`PM6:NFA-C` 为私有本地体系，公开复现请运行 `python paper/reproduce_joss_examples.py`（内置 `1CRN.cif`、`MgAl2O4_spinel.cif`、`CH3Cl` 双 Cube）。

---

## 核心能力与状态总览

| 模块 | 状态 | 核心能力与边界说明 |
| :--- | :---: | --- |
| **实时 GPU 多图层渲染** | `Production` | 7 种着色风格（含 Tachyon `AoChalky`）、Post-SSAO、2×2 SSAA、WBOIT 半透明、图层拖拽重排、4 维 Undo/Redo（图层/风格/等值面/测量） |
| **WGSL `@compute` BVH 光追** | `Production` | 无 RTX/OptiX 绑定；支持球棍、蛋白 `CartoonMesh` 飘带与双 Cube 半透明壳层，含软阴影、2-Bounce GI、景深与 600 DPI 嵌入式双单位色标棒/比例尺（无 Snell 折射） |
| **MD 轨迹、多模型与动画** | `Production` | `.xtc` 流式读取 + `.xtc.idx` 侧车缓存、`.dmtj` v1/v2、实时 **PBC 去跨盒 (`Whole`)**、多模型 **Kabsch 刚体叠合**、纯 Rust **GIF89a** & 可选 `ffmpeg` **MP4** 导出 |
| **生物大分子二级结构** | `Production` | PDB/mmCIF、`Cartoon` 飘带与箭头、**Kabsch–Sander DSSP**（`is_dssp = true`，`H > B/E > G > I`）与启发式模式（`is_dssp = false`） |
| **晶体与量子体数据** | `Production` | 原生 `.cif` 对称展开、RGB 晶胞框、`rayon` 并行 Marching Cubes、多槽位 `QcVolumeStudio`、ESP/RDG 联动分析；配位多面体与密勒晶面 `(hkl)` 在光追导出时合并渲染 |
| **OSC 形貌与物理 SASA** | `Production` | 共轭核心 PCA / Herman `S`、O(N) 二聚体扫描、**Shrake–Rupley SASA**（`is_heuristic_proxy = false`，支持最小镜像 PBC）与体素代理值对照、非共价氢键/卤键/硫属锁 |
| **AI MCP / 自动化 / 导出** | `Production` | 内置 `molnova mcp`（6 工具 fail-closed 沙箱）、`molnova.scene.v1`、离线 `.mvsj`、安全 VMD-Tcl、17 种文本/矢量/场景格式 + PNG/TIFF/光追 + GIF/MP4 + 离线 CSP 3D HTML |
| **第一人称探索沙盒** | `Preview` | `Shift+F` 漫游（`HEURISTIC_TOY_PHYSICS` 仅供直观预览，非物理 MD）；可选 `--features gamepad` |

---

## 工程与质量指标

- **代码规模**：`96,133` 行 Rust，`196` 个 `.rs` 文件，`8` 个工作区 crate，Git 追踪文件从 `1,209` 精简至 **`430`**。
- **测试覆盖**：`363` 个库单测（`crates/`）+ `149` 个集成/E2E 测试（`tests/`），`molnova-app` 合并收敛为 `25` 个 `[[test]]` 目标。
- **安全与跨端 CI**：生产代码 `0` 个 `.unwrap()`；GitHub Actions 覆盖 **Windows WARP / Linux Lavapipe / macOS Metal** 三端；`5/5` 上游 `molnova.scene.v1` 生态仓（`MolForge` / `WaveCraft` / `DynaMol` / `DynaMol-Studio` / `GROMACS-GUI`，并衔接 `CalChem` 电子结构工作流）已联通。

---

## 许可证与引用

基于 **[MIT License](./LICENSE)** 开源（元数据见 [`CITATION.cff`](./CITATION.cff)）。

```bibtex
@software{yang2026molnova,
  author    = {Yang, Dewu},
  title     = {MolNova: Pure-Rust GPU Molecular, Trajectory, and Volumetric Visualizer},
  version   = {4.3.7},
  year      = {2026},
  publisher = {Zenodo},
  doi       = {10.5281/zenodo.24932741},
  url       = {https://doi.org/10.5281/zenodo.24932741}
}
```
