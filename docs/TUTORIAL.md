# MolNova v4.3.1 完整用户说明书与进阶教程

> **MolNova** 是一款纯原生 Rust（`wgpu 30` + `egui 0.37` + `winit 0.30`）打造的 GPU 加速分子、轨迹与体数据桌面可视化软件。零 Python、零 Conda、零 Electron 依赖，支持 **Windows / Linux / macOS** 三大桌面平台与无头（Headless）CLI / JSON IPC 批量出图。

![MolNova Demo](assets/molnova_demo.gif)

![MolNova v4.3.1 Desktop GUI](assets/gui_main_window.png)

| 科学分析面板（OSC 形貌 / 渗流 / MD / 量化） | 全 118 号元素周期表 & 专业色彩定制工作室 |
| :---: | :---: |
| ![MolNova Analysis Tab](assets/gui_analysis_tab.png) | ![MolNova Periodic Table](assets/gui_periodic_table.png) |

---

## 目录

1. [安装与快速启动](#1-安装与快速启动)
2. [界面布局与基础导航](#2-界面布局与基础导航)
3. [多图层 VMD 风格渲染与 6 种着色风格](#3-多图层-vmd-风格渲染与-6-种着色风格)
4. [全 118 号元素周期表、8 套主题与字体缩放](#4-全-118-号元素周期表8-套主题与字体缩放)
5. [科学分析工作室（OSC 形貌 / MD 动力学 / 量化体数据）](#5-科学分析工作室osc-形貌--md-动力学--量化体数据)
6. [第一人称游戏探索模式（OPV Explorer & VMD-IMD v2）](#6-第一人称游戏探索模式opv-explorer--vmd-imd-v2)
7. [Multiwfn 一键联动（隔离沙箱与异步执行）](#7-multiwfn-一键联动隔离沙箱与异步执行)
8. [VMD-Tcl 控制台与透明白盒工作流配方](#8-vmd-tcl-控制台与透明白盒工作流配方)
9. [统一导出中心（16 格式 + 离线交互式 3D HTML）](#9-统一导出中心16-格式--离线交互式-3d-html)
10. [无头 CLI 与 JSON IPC 自动化](#10-无头-cli-与-json-ipc-自动化)
11. [快捷键速查表](#11-快捷键速查表)
12. [常见问题排查与科学诚实边界](#12-常见问题排查与科学诚实边界)

---

## 1. 安装与快速启动

### 方式 A：直接下载预编译二进制（推荐）
前往 [GitHub Releases](https://github.com/yangdw2024/MolNova/releases/latest) 下载对应平台包：
- **Windows x64**：`MolNova-v4.3.1-windows-x86_64.zip`（免安装便携版）
- **Linux x86_64**：`MolNova-v4.3.1-linux-x86_64.tar.gz`
- **macOS Apple Silicon**：`MolNova-v4.3.1-macos-arm64.tar.gz`
- **macOS Intel**：`MolNova-v4.3.1-macos-x86_64.tar.gz`

> **macOS 首次启动提示**：未签名构建如遇 Gatekeeper 拦截，请执行一次：
> ```bash
> xattr -d com.apple.quarantine <molnova 二进制路径>
> ```

### 方式 B：包管理器薄壳启动器（自动拉取并校验 `SHA256SUMS.txt`）
```bash
# Python / PyPI（Debian/Ubuntu/macOS 建议 pipx 或 uv tool）
pip install molnova
molnova --version
molnova --self-test
molnova

# Node.js / npm
npx molnova
npx molnova --self-test

# Rust / crates.io
cargo install molnova-app
molnova
```

---

## 2. 界面布局与基础导航

- **左侧可拖拽工作区**（4 大标签页）：
  1. `结构 (Structure)`：文件概览、分子类别分组（`DON / ACC / DIO / SOL` 一键隐藏/只看）、超胞扩展 `a × b × c`、结构层级树。
  2. `渲染 (Style)`：球棍 / 甘草棒 / 超球 / 空间填充 CPK / 线框 / 点云、6 种 GPU 着色风格、多图层叠加与独立透明度。
  3. `工具 (Tools)`：选区 DSL（`element C or element N`、`resname DON`、`not element H`）、命名选区、几何测量（距离 / 键角 / 二面角，支持 PBC 最小镜像）。
  4. `分析 (Science)`：OSC 形貌与堆叠、MD 轨迹分析、非共价相互作用、量子/ESP/RDG 体数据等值面工作台。
- **中央 3D 视口**：右上角自带精确 3D 坐标轴 Gizmo（`+X/-X/+Y/-Y/+Z/-Z`、等轴测、适配视角、正交/透视切换、步进旋转与画布背景预设）。
- **右侧可拖拽属性检视器**：左键点击任意原子即时显示原子序号、元素、残基、坐标与电荷。
- **顶部菜单栏**：`文件`（打开/拖入/保存工程/最近文件）、`导出中心`、`Tcl 控制台`、`周期表与调色`、`主题与字体`、`关于`。
- **偏好自动记忆**：主题、强调色、字体/字号、画布背景、透明导出开关与最近文件在退出时自动原子写入用户配置目录 `preferences.json`，下次启动自动恢复。

---

## 3. 多图层 VMD 风格渲染与 6 种着色风格

- 支持叠加多个独立选区图层（每个图层拥有独立的绘制模式、半径、着色与不透明度）。
- **6 种实时 GPU 着色风格**：ChimeraX/PyMOL Soft Clay、Studio PBR、Publication Goodsell/Toon（解析描边）、Glossy Metallic、Rim Glow、Flat Technical。
- **2-Pass 半透明等值面深度预写**：Pass 1 锁定最近外表面深度（`ColorWrites::empty()`），Pass 2 按 `LessEqual` 进行透明着色，彻底消除双层条纹与背面穿模。

---

## 4. 全 118 号元素周期表、8 套主题与字体缩放

- **118 号元素周期表与专业色彩工作室**：自由拖动窗口，按家族筛选或高亮当前分子包含的元素，支持自定义单元素 RGB、2D HSV 调色盘、晶胞边框色、3D 背景色与一键恢复默认。
- **8 套界面主题 + 7 种强调色 + 字号缩放**：支持深色与浅色主题一键切换，字号缩放 `0.85×–1.35×`，并支持导入任意本机 `.ttf/.otf/.ttc` 字体。

---

## 5. 科学分析工作室（OSC 形貌 / MD 动力学 / 量化体数据）

| 模块 | 核心功能 | 科学披露说明 |
| :--- | :--- | :--- |
| **OSC 有机光伏形貌** | 共轭核心 PCA 平面法向、Face-on/Edge-on 倾角直方图与 Herman `S` 参数、O(N) D–A/D–D/A–A 二聚体扫描（`d_π` 与侧向滑移）、3D 体素相域与 Z 渗流、批量导出 Gaussian 16 三单点耦合任务包 | 界面接触面积代理显式标注 `is_heuristic_proxy = true` |
| **MD 轨迹与结构** | Kabsch RMSD、流式 Welford RMSF、质量加权 `R_g(t)`、PBC 解包裹 `MSD(t)` 与 Einstein 扩散系数 `D`、轴向密度 `ρ(z)`、O(N) RDF `g(r)` + 配位数 `N(r)`、氢键 / 卤键 (`C–X···Y`) / 硫族锁 (`S···O/F/N`) | 支持 `.xtc`、`.trr`、`.dcd`、多帧 `.gro`、`.lammpstrj`、`XDATCAR`；拓扑/轨迹原子数不匹配将显式报错退出 |
| **体数据与波函数** | Gaussian `.cub` / OpenDX / CCP4 / XSF / PHI 等值面、Multiwfn Module-12 兼容 ESP 极值与表面描述符 (`A_tot, V_s,max, V_s,min, σ²_tot, ν, Π, MPI`)、2D RDG 散点刷选联动 3D 等值面、2D 切片热图 | `Cube` 强制拦截 `NaN`/`Inf` 体素、整数溢出与超安全阈值体素维度 |

---

## 6. 第一人称游戏探索模式（OPV Explorer & VMD-IMD v2）

按 **`Shift + F`** 进入第一人称飞行探索模式，适合深入数万至数十万原子周期性 OPV 共混盒内部观察微观堆叠与通道：

- **移动与视角**：`WASD` 平移、鼠标环顾、`Q/E` 上下升降、`Shift` 加速、手柄（`gilrs`）左/右摇杆与扳机。
- **OPV 视觉预设快捷键**：
  - `F6`：`AlkylGhost`（弱化烷基侧链，突出共轭骨架）
  - `F7`：`PhaseView`（给体/受体相区染色）
  - `F8`：`Orientation`（按 π 平面取向 Face-on / Edge-on 上色）
  - `F9`：`InterfaceDimers`（高亮 D–A 界面二聚体）
- **舒适与安全门禁**：`Esc` 或窗口失焦自动解锁鼠标并清零速度；支持 `Alt` 临时释放鼠标操作界面。
- **实时 VMD-IMD v2 客户端**：对接 GROMACS `-imdport`，支持握手、坐标/能量流式接收（含温度/总能量微图）与有界受力牵引。
- **本地 Toy Relaxation 沙箱**：显式标记 **`HEURISTIC_TOY_PHYSICS` / `SANDBOX_MODE`**，仅供直观几何预览，**不代表真实热力学力场积分**。

---

## 7. Multiwfn 一键联动（隔离沙箱与异步执行）

在左侧 `分析 → 量子/等值面` 中指定本机 `Multiwfn_noGUI` / `Multiwfn` 与波函数文件（`.fch`/`.fchk`/`.wfn`/`.molden`）：
- **零硬编码**：自动探测 `MULTIWFN_BIN` 或系统 `PATH`，也支持手动定位。
- **隔离沙箱**：每次计算使用独立临时目录 `molnova_mwfn_<pid>_<stamp>`，自动设置 `Multiwfnpath` 并拷贝同级 `settings.ini`，避免双版本串扰和 `fort.*` 污染。
- **异步非阻塞 + RAII 清理**：后台线程运行，UI 显示实时阶段/耗时并支持一键取消；取消或退出时 `ActiveProcessGuard` 自动结束子进程并删除临时目录。
- **安全门禁与版本契约**：仅允许 `Multiwfn` / `Multiwfn_noGUI` 文件名且禁止指向临时目录；检测到 `2026+` 启动横幅时会提示核对 Menu 5/20 与 3.8 的契约差异。

---

## 8. VMD-Tcl 控制台与透明白盒工作流配方

- **Tcl 控制台**：支持执行 `.tcl` / `.vmd` 脚本及交互指令（`rotate x/y/z by <deg>`、`scale by <f>`、`display projection`、`pbc box`、`hide element H` 等）。
- **白盒工作流配方**：所有一键可视化配方均展开为可勾选、可改参数、可预览与导出为相对路径 `.tcl` 的透明步骤，拒绝黑盒宏封装。

---

## 9. 统一导出中心（16 格式 + 离线交互式 3D HTML）

| 分类 | 支持格式 |
| :--- | :--- |
| **出版级图像** | PNG（自定义 1080p/2K/4K、透明背景）、无损 300/600 DPI TIFF、矢量投影 SVG |
| **结构 / 量化输入** | PDB（`CRYST1` + `CONECT`）、GRO、XYZ / ExtXYZ、MOL V2000、Gaussian `.gjf`、ORCA `.inp` |
| **3D 网格** | Wavefront OBJ（含材质分组）、STL（适配 Blender / PowerPoint 3D） |
| **数据 / 论文 SI** | Excel CSV（UTF-8 BOM）、JSON 元数据、LaTeX 三线表、Markdown 汇总表 |
| **交互网页 & 复现脚本** | **离线单文件交互 3D HTML**（0 外链、严格 CSP、防 XSS）、**相对路径** VMD-Tcl (`.tcl`) |

> **2D 科研出图与 UI 主题解耦**：`plotting.rs` 默认使用 **ACS 粗体纯白底**，同时支持 `Nature 极简`、`透明黑字` 与 `暗色汇报`，内置 Okabe-Ito 色盲友好配色与成对 X/Y 反轴开关。

---

## 10. 无头 CLI 与 JSON IPC 自动化

```bash
# 查看版本与帮助
molnova --help

# 结构 + 轨迹帧 + 高斯 Cube + Tcl 视角脚本 -> 离屏 PNG + 元数据 JSON
molnova --open blend.gro --traj prod.xtc --frame 42 --cube esp.cub --iso 0.02 \
        --tcl view.tcl --screenshot render.png --scene-json meta.json --width 1920 --height 1080

# GPU 与环境诊断（日志统一走 stderr，stdout 为纯净 JSON）
molnova --diagnose-json -

# JSON IPC 批处理（文件或 stdin '-'）
echo '{"open":"blend.gro","rotate_y_deg":35,"screenshot":"out.png","width":1280,"height":720}' | molnova --ipc-json -
```

---

## 11. 快捷键速查表

| 快捷键 | 功能 |
| :--- | :--- |
| `鼠标左键拖拽` | 360° 无万向锁四元数旋转视角 |
| `鼠标右键/中键拖拽` | 平移视角 |
| `滚轮` | 缩放视角 |
| `左键单击原子` | 拾取并打开右侧属性检视器 |
| `Shift + F` | 进入 / 退出第一人称游戏探索模式 |
| `F6` / `F7` / `F8` / `F9` | OPV 预设：`AlkylGhost` / `PhaseView` / `Orientation` / `InterfaceDimers` |
| `WASD` / `Q` / `E` | 探索模式平移 / 垂直升降 |
| `Esc` | 解锁鼠标光标 / 退出探索捕获 |

---

## 12. 常见问题排查与科学诚实边界

- **读取 UTF-16LE / GBK 中文注释文件**：内置 `molnova_io::encoding::decode_text_bytes` 自动依次探测 `UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK`。
- **超大文件保护**：`read_text_file_bounded` 启用 128 KiB 头部探针与 OS 可用内存余量护栏（预留 `max(2 GiB, 20%)`），超限拒绝静默 OOM。
- **退化晶胞保护**：`UnitCell` 自动拒绝 `|det(lattice)| ≤ 1e-8` 的奇异/零体积盒。
- **科学方法边界**：详见 [VALIDATION.md](VALIDATION.md)（二级结构非 DSSP 时标 `is_dssp = false`；OSC 界面代理标 `is_heuristic_proxy = true`；大体系超 `250k` 实例标 `PROXY_VIEW`；Toy 沙箱标 `HEURISTIC_TOY_PHYSICS`）。
