# MolNova v4.2 桌面可视化与科研分析用户手册 (User Guide)

欢迎使用 **MolNova v4.2** —— 基于纯原生 Rust + `wgpu` + `egui` 构建的高性能分子结构可视化与有机光电材料科研分析桌面应用（目标平台：Windows x64，`x86_64-pc-windows-msvc`，完全离线运行，零 Python / Conda 依赖）。

---

## 1. 快速入门、硬件要求与文件导入 (Quick Start & Formats)

### 1.1 运行环境与硬件说明
- **操作系统**：Windows 10 22H2 (Build 19045, x86_64) 已实机核验；Windows 11 需待外部物理机复测（见 `docs/qa/windows_matrix.md`）。
- **图形硬件**：支持 Vulkan / DirectX 12 的独立显卡或核显（推荐 2 GB+ 显存；本版本已于 `NVIDIA GeForce RTX 5060 Ti` + 驱动 `591.86` 完成全量核验）。
- **启动方式**：
  - **便携版（Portable，推荐）**：解压 `dist/MolNova-portable.zip`（4.47 MB，支持中文与空格目录）后直接双击 `MolNova.exe`；无需管理员权限。
  - **签名与安全说明**：本发行版为**未签名（Unsigned）**原生程序；首次运行前请核对 `SHA256SUMS.txt` 中的 SHA-256 哈希，切勿绕过操作系统安全警告。
  - **无头 CLI 诊断与批量渲染示例**（均已由发布二进制实测通过）：
    ```powershell
    MolNova.exe --diagnose-json diag.json
    MolNova.exe --open sample.pdb --scene-json scene.json --screenshot scene.png --width 1280 --height 720
    ```

### 1.2 支持的格式与限制
- **静态坐标与拓扑**：
  - `PDB`（含 Hybrid-36 超过 99,999 原子序列号）、`GRO`（自动 nm→Å 转换与三斜晶胞）、`PQR`、`PSF`（纯拓扑文件无坐标时显式拒绝并提示先加载坐标）、`XYZ` / Extended XYZ、`MDL MOL / SDF` (V2000/V3000)、`Tripos MOL2`、`VASP POSCAR/CONTCAR`（含 Selective dynamics 与正/负缩放因子）。
- **动力学轨迹**：
  - `XTC` (GROMACS 压缩轨迹)、`TRR` (GROMACS XDR 单/双精度)、`DCD` (CHARMM/NAMD 含大小端与 Fortran 尾长度校验)、`LAMMPS Dump`（自动按原子 ID 重排并支持三斜与缩放坐标）、`VASP XDATCAR`（支持 NPT 变晶胞）。
- **体数据与电子密度**：
  - `Gaussian CUBE`（Bohr↔Å 与 MO 轨道头）、`OpenDX (APBS)`、`CCP4 / MRC`（大小端与 MAPC/MAPR/MAPS 轴置换）、`DelPhi PHI`（未知/UHBD 变体显式拒绝报错）、`XCrySDen XSF / AXSF`。

---

## 2. 视口操控、快捷键与 LOD / 100M 流式说明 (Controls & LOD Labels)

### 2.1 鼠标与键盘操控
- **左键拖拽**：围绕场景中心进行 3D 轨道旋转（Orbit）。
- **右键拖拽 / Shift+右键 / 按住 Space 拖拽**：平移视口（Pan）。
- **鼠标滚轮**：无级缩放（Zoom）。
- **快捷键**：`R` 重置视角、`T` 顶视图、`S` 侧视图、`P` 透视/正交切换、`=` 居中适配（Fit Bounds）、`F` 聚焦选区；当焦点处于文本输入框时自动屏蔽单键视口快捷键。

### 2.2 LOD 标签与 100M 原子流式能力边界（重要声明）
- 状态栏实时显示当前渲染策略标签：`AutoLOD`（近景球体 Ray-Casting Impostor，中景/远景平滑点云降级，带 15% 滞回防闪烁）或 `StreamingProxyLOD`（超大规模流式代理）。
- **100M（1 亿）原子支持声明**：MolNova 对 10M / 100M 级超大体系提供**完整外存分块数据（`.mnov`）+ 有界代理采样 LOD（`StreamingProxyLOD`，单帧显存实例预算与 CPU Private Bytes `< 2 GiB`）**，并**不保证逐原子全精度 1 亿实例满帧绘制**；精确测量与点选回读时按需从磁盘冷区提取无损 `f64` 坐标。

---

## 3. 交互式选择语言 DSL (Selection DSL)
在右侧选择面板输入表达式即可按 64 位位图并行实时过滤百万级原子：
- **基础属性**：`elem C`、`name CA`、`resname PM6`、`chain A`、负残基号 `resid -5`、含空格引号名称 `name "O 1"`。
- **逻辑组合**：`name CA and resname ALA`、`elem C or elem N`、`not elem H`。
- **空间范围**：`within 5.0 of resname Y6`（距离 Y6 小于 5.0 Å 的全部原子）。
- **安全防护**：严格拒绝括号超深递归与任何 Shell 命令/注入字符，并给出列号提示。

---

## 4. 几何结构精确测量 (Geometric Measurements)
1. 在三维视口中拾取原子（精确深度缓冲 GPU Picking，半透明体数据不劫持原子拾取）。
2. **两点距离**（Å）、**三点键角**（`[0°, 180°]`）、**四点有符号二面角**（`[-180°, 180°]`），支持 **PBC 周期性最小镜像开关**。
3. 所有测量值基于冷区 `f64` 坐标计算；共线或零长度退化几何显式报错，绝不返回伪 `0` 或 `NaN`。

---

## 5. 动力学轨迹回放与时间轴 (MD Trajectory Timeline)
- 载入匹配拓扑的 `.xtc` / `.trr` / `.dcd` / `.gro` 轨迹后，底部时间轴自动激活（支持播放/暂停、单步前/后跳、首尾帧、快速拖拽与循环边界）。
- 拓扑与轨迹原子数不一致时安全拒绝加载，绝不污染当前结构与键表。
- 支持 Kabsch 刚体对齐 RMSD 与 $O(\text{atoms})$ 流式 Welford RMSF 分析（单位严格为 Å）。

---

## 6. 有机太阳能电池 (OSC) 科学分析 (Organic Photovoltaics Analysis)
1. 打开右侧 **OSC Analysis** 面板，显式导入用户自定义的给体（Donor）/ 受体（Acceptor）残基或 CSV 规则表（**严禁按元素自动臆测**；未提供标签规则前按钮保持禁用）。
2. **微观相域与界面估计**：采用 $O(N)$ 空间体素与跨周期边界（PBC）接触网格计算相域特征尺寸（Å）；**方法边界说明**：接触界面代理（`contact_area_proxy_angstrom2`）显式标注 `is_heuristic_proxy = true`，不得作为绝对物理表面积定论。
3. **$\pi-\pi$ 堆积与端基取向**：所有用户配置的截断阈值（质心距、面距、侧向滑移、平面法线夹角）均完整写入输出报告 `applied_params`，不写死为普适科学常量。
4. **GROMACS XVG 与 CSV 导出**：支持多曲线 XVG 解析与 Excel UTF-8 BOM 兼容 CSV 导出（附带单位、参数与源文件 SHA-256）。

---

## 7. 体数据等值面与 2D 切片 (Volume & Isosurfaces)
- 支持 `.cube`、`.dx`、`.mrc`、`.phi`、`.xsf` 标量场流式分块加载，超大规模网格自动磁盘分页避免 OOM。
- **Marching Cubes 等值面**：支持正/负双阈值（HOMO/LUMO 轨道瓣）、显存预算限制与可取消生成。
- **2D 正交切片**：支持 X/Y/Z 轴半透明切片与 Viridis / Cool-Warm / Jet / Turbo / Grayscale 科学色图。

---

## 8. 工程存档、导出与基准测试文件校验 (Project, Export & Reference SHA-256)
- **工程存档（`.mproj`）**：采用临时文件 + `fsync` + 备份旋转原子提交；断电中断时自动清理 `.mproj.tmp` 或从 `.mproj.bak` 恢复旧工程，并严格拦截路径穿越与未授权外部路径。
- **导出功能**：支持高分辨率 PNG（含透明/不透明背景与源数据指纹）及带单位/SHA-256 的选区/测量/科学分析 CSV。
- **标准验证数据参考指纹**：
  - 321,554 原子真实 OSC PDB（`ydw-PM6-FClFCl.pdb`）：`SHA-256 = 05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936`
  - 69,110 原子真实 GRO（`FClFCl_md2.gro`）：见 `evidence/P8-06/smoke_report.json`
- **本地诊断日志**：默认保存在 `%APPDATA%\MolNova\logs`（可在「关于 MolNova v4.2」查看），完全离线、零网络遥测。
