# MolNova Workspace Agent Guardrails

- **No Fabricated PASS or Artifacts**: Never claim PASS for untested OS/GPU targets or missing tools. Mark untested external OS/hardware as `BLOCKED_EXTERNAL` and missing build tools (e.g., Inno Setup `ISCC.exe`) as `BLOCKED_TOOL`. Never copy `molnova.exe` to fake a Windows `Setup.exe` installer.
- **Gate Evidence Format (`gate_v2.py`)**:
  - Write `review.json` as UTF-8 **without BOM**.
  - Each entry in `checks[].evidence` must reference a **single** existing non-empty filename (never comma-separated filenames).
  - Ensure `code_commit` matches `git rev-parse HEAD` before running `gate_v2.py verify <ID>`.
  - Visual tasks (`requires_visual_evidence: true`) must place a real `>= 640x360` GPU-rendered `scene.png` in both `evidence/<ID>/scene.png` and `state/evidence/<ID>/scene.png`.
- **Clean Working Tree Under Tests**: Tests must write temporary outputs to `std::env::temp_dir()` unless an explicit opt-in env var is set, so `cargo test --workspace` never leaves untracked or modified files in `docs/` or `evidence/`.

---

<!-- OPV-ECOSYSTEM-GOVERNANCE-V1 -->
## OPV 全链路生态协同与顶刊出图执行规范

> 本仓库属于 **yangdw2024 有机光电（OPV/OSC）8 仓库一体化计算生态**（`osc-papers-daily` → `MolForge` → `CalChem`/外部量化 → `WaveCraft` → `DynaMol`/`GROMACS-GUI`/`GROMACS-Studio`/`LAMMPS` → `MolNova`）。完整架构图、3 份跨仓库 JSON 契约与跨仓执行提示词请务必先阅读 **[`docs/OPV_ECOSYSTEM_BLUEPRINT.md`](docs/OPV_ECOSYSTEM_BLUEPRINT.md)**。

- **本仓库唯一核心定位（`MolNova`）**：对标并超越 VMD + Tachyon 的纯原生 Rust (`wgpu` + `egui` + WGSL) 3D 分子/大轨迹渲染与 MD 后处理出版旗舰
- **本仓库必须承担的职责**：
  - 承接全生态（`DynaMol`、`GROMACS`、`LAMMPS`、`WaveCraft`、`MolForge`）的超大体系轨迹（`.xtc` / `.dmtj` / `.gro` / `.pdb`）与体积网格（`.cub`）可视化
  - 提供超越 VMD+Tachyon 的 600 DPI 顶刊 3D 渲染预设（`Journal Glossy CPK + IGMH`、GTAO/SSAO + 柔影 / 离线多采样累积渲染、线性色彩空间无失真色标、透明底输出与比例尺）
  - 支持 `molnova.scene.v1` 场景清单解析与无头批渲染 CLI，`molnova-science` 内置 2D 图表严格对齐 `ecofig.style.v1`
- **本仓库严禁越界的红线**：
  - 严禁内置量子化学 SCF 求解器或文献爬虫
  - 严禁在渲染与导出中引入 Python / Electron 运行时依赖
- **跨仓库数据与出图契约**：消费 `molnova.scene.v1`、`.xtc`、`.dmtj`、`.gro`、`.cub`；产出 600 DPI PNG/TIFF、真矢量 SVG、Origin CSV 与 LaTeX/Word 三线表。
- **顶刊出版级出图强制标准（对齐 WaveCraft `ecofig.style.v1` & MolNova `molnova.scene.v1`）**：
  - 2D 图表一律与深色 UI 壳层解耦，默认纯白底 `#FFFFFF`（或 Alpha 透明底 `transparent-pub`），采用 Bold Arial/Helvetica（中文配宋体/微软雅黑）+ 真数学/LaTeX 符号排版（禁代码下划线与 `uppercase` 破坏符号），默认采用 `okabe-ito` / `classic-br` 顶刊色盲友好调色板（禁用 Matplotlib 默认 `tab10`），同步支持 600 DPI PNG/TIFF + 真矢量 SVG + Origin CSV / 三线表导出；
  - 3D 顶刊渲染统一遵循线性色彩空间与 `molnova.scene.v1` 场景移交契约，交由 `MolNova` 输出超越 VMD + Tachyon 质感的 600 DPI 透明/白底高光 AO 大图。
- **主仓唯一性与经典验证体系纪律**：
  - 开发与发版前先核验 `git remote -v` 与 `git log -n 1`，确保仅在最新上游同步主仓开发（杜绝在历史 `work/` 克隆副本上分叉开发）；版本迭代严格服从用户指定的补丁序列（如 `v4.3.x`），不擅自跨次版本号。
  - 基准测试、文档展示与论文插图必须选用真实、经典、体量适中的顶刊体系（如 321k `PM6:NFA-C` 共混膜、真实双 Cube `TT4F` ESP、经典蛋白 `1CRN` mmCIF、经典晶体 `MgAl2O4` 尖晶石 `.cif`），严禁编造数据或盲选极端难算体系。
- **3D 出版级画质与逐像素目检铁律（上限必须超越 WaveCraft / VMD+Tachyon）**：
  - **等值面零面片感**：Marching Cubes 网格必须执行共点焊接 + 2 轮保体积 Taubin 平滑（λ = 0.48, μ = -0.50）与面积加权平滑法线重算；WGSL 光追三角形必须通过重心坐标 (1-u-v, u, v) 逐像素插值顶点法线与顶点颜色，严禁取单面平均法线/颜色。
  - **玻璃材质与纯白纸底保真**：半透明 ESP/IGMH 采用 VMD `EdgyGlass` 菲涅尔透射（正面清透显露内部骨架、边缘高饱和不加白雾）+ 3-Panel 棚拍柔光箱 Clearcoat 高光；软膝盖/Filmic 色调映射**仅作用于前景命中辐射度**，绝不得将纯白背景 `#FFFFFF` 压灰。
  - **紧致出版构图与全几何包围盒**：自动构图使用按旋转后相机右/上基矢投影的 `fit_bounds_tight`（主体占可用画幅 ~80%，左侧开启色标棒时预留安全边距），包围盒必须并入全分子骨架（含 `Cartoon`）、体积等值面与晶胞 8 顶点，杜绝松散留白或边缘裁切。
  - **Cube 分子建键**：从 Gaussian Cube 提取分子结构时，必须显式启用元素感知共价半径推断（`BondInferPolicy { enabled: true, .. }`），禁止沿用默认 `enabled: false` 导致端基（如 `-C≡N`、`-F`）悬空漏键。
  - **交付前必目检**：每次修改着色器、构图或导出代码后，必须用 `target/release/molnova.exe` 实拍 600 DPI 样图并用图像查看工具逐像素确认零漏键、零裁切、零白雾与零黑边。
