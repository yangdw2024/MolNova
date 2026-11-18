# MolNova 桌面可视化与科研分析用户手册 (User Guide)

欢迎使用 **MolNova** —— 面向现代硬件的高性能分子结构可视化与有机光电材料科学分析计算平台。

---

## 1. 快速入门与文件导入 (Quick Start & Import)
### 1.1 启动方式
- **便携版 (Portable)**: 解压 `MolNova-v4.0.0-windows-x64-portable.zip` 后直接双击 `molnova.exe`。
- **安装版 (Installer)**: 运行 `MolNova-4.0.0-windows-x64-Setup.exe`，按向导安装并创建桌面快捷方式。

### 1.2 支持的格式矩阵
- **静态坐标与拓扑**:
  - `PDB` / `PQR` / `PSF`: 生物大分子与有机小分子标准结构。
  - `GRO`: GROMACS 速度与三斜周期性晶胞。
  - `XYZ` / `MOL` / `SDF` / `MOL2`: 常用化学交换格式。
  - `POSCAR` / `VASP`: 固体与表面晶格。
- **动力学轨迹**:
  - `TRR` (GROMACS 二进制), `DCD` (CHARMM/NAMD), `LAMMPS Dump`, `XDATCAR` (VASP 轨迹)。
- **体数据与电子密度**:
  - `CUBE`: 高斯/ORCA 轨道与电荷密度。
  - `DX`: OpenDX / APBS 静电势场。
  - `MRC` / `CCP4`: 冷冻电镜与电子云密度图。

---

## 2. 交互式选择语言 DSL (Selection DSL)
在右侧选择面板输入高级选择表达式，即可实时高亮与过滤目标原子：
- **按元素**: `elem C`, `elem O`, `elem N`
- **按原子名称**: `name CA`, `name N`, `name C1`
- **按残基名称**: `resname ALA`, `resname PM6`, `resname Y6`
- **按链标识**: `chain A`, `chain B`
- **逻辑组合**: `name CA and resname THR`，`elem C or elem N`
- **空间范围选择**: `within 5.0 of resname Y6`（选择距离 Y6 5.0 Å 内的所有原子）

---

## 3. 几何结构精确测量 (Geometric Measurements)
1. 在三维视口中左键点击选择原子。
2. **两点**: 自动计算精确三维欧氏距离（含周期性边界最小镜像修正），单位为埃 (Å)。
3. **三点**: 计算键角（度，范围 $[0, 180^\circ]$）。
4. **四点**: 计算二面角（度，范围 $[-180^\circ, 180^\circ]$）。
5. 结果可在测量面板历史记录中统一查看并一键导出为 CSV。

---

## 4. 动力学轨迹回放与时间轴 (MD Trajectory Timeline)
- 载入 `.trr` 或 `.dcd` 轨迹文件后，底部时间轴面板自动激活。
- **播放 / 暂停**: 空格键或点击播放控制按钮。
- **帧滑动条 (Seek)**: 任意拖动快速跳转至目标时间步。
- **自适应 LRU 缓存**: 支持后台预加载，长程轨迹播放无需重复读取磁盘。

---

## 5. 有机太阳能电池 (OSC) 科学分析 (Organic Photovoltaics Analysis)
1. 展开右侧 **OSC Analysis** 面板。
2. 配置给体 (Donor) 与受体 (Acceptor) 残基规则（例如 `PM6` 与 `Y6`）。
3. **微观相域聚集度 (Phase Domain)**: 评估双连续互穿网络聚集度与相分离程度。
4. **$\pi-\pi$ 堆积识别**: 自动检测共轭芳香环，识别 Face-to-Face 与 T-shaped 堆积对。
5. **端基取向分析 (Endgroup)**: 统计受体端基二面角与平行度分布。
6. **科学报表导出**: 支持将分析结果连同 XVG 曲线导出为规范 CSV 报表。

---

## 6. 体数据等值面与 2D 切片 (Volume & Isosurfaces)
1. 加载 `.cube`, `.dx` 或 `.mrc` 文件。
2. **Marching Cubes 等值面**: 拖动 **Isovalue** 滑块调整阈值，支持正负轨道瓣自适应生成。
3. **2D 正交切片**: 选择 X, Y, Z 轴切片，拖动切片位置。
4. **科学着色色图**: 支持 Viridis, Cool-Warm, Jet, Turbo, Grayscale 切换。
5. **带数字指纹导出**: 导出的切片图片自动附带源网格的 SHA256 哈希值，确保科研数据可追溯。

---

## 7. 常见问题与错误排查 (Troubleshooting)
- **Q: 双击打不开或启动报错？**
  - 请确认显卡支持 Vulkan / DirectX 12 且驱动更新至较新版本。
- **Q: 文件加载提示 Truncated Data？**
  - 文件在传输过程中被意外截断。MolNova 安全引擎拒绝解析损坏输入以避免数据误导，请重新校验源文件。
- **Q: 超大轨迹内存不足？**
  - 请在设置中调小轨迹缓存帧数窗口大小（默认 8 帧），启用分块流式读取。
