# MolNova v4.0 Final Release Gate Specification (F8-01)

## 1. 门禁总览 (Executive Summary)
本规范为 MolNova 发布前终验（Final Gate）最高级别质量标准与跨模块回归规约。所有功能模块、核心算法、科学计算与 GPU 渲染链路必须在纯 Rust 无人值守环境下通过严格门禁核验。

严禁任何伪造测试与虚假 PASS；任何单点测试失败立即阻断发布。

---

## 2. 覆盖范围与多格式矩阵 (Scope & Multi-Format Matrix)
### 2.1 结构与坐标解析 (Structure & Coordinates)
- **PDB / PQR / PSF**: 标准原子残基拓扑、各向同性 B-factor、电荷与电负性半径。
- **GRO (GROMACS)**: 速度与纳秒时间步、三斜晶胞 Box 向量。
- **XYZ / Extended XYZ**: 周期性晶胞与多分子记录。
- **MDL MOL / SDF (V2000/V3000)**: 单分子与批量化学数据库，杜绝自环键与越界原子。
- **Tripos MOL2**: TRIPOS 分子、原子、芳香键型与 CRYSIN 晶胞。
- **VASP POSCAR**: 分数 Direct 与笛卡尔坐标投影。

### 2.2 动力学轨迹 (Molecular Dynamics Trajectories)
- **GROMACS TRR**: XDR 大端序二进制轨迹，全双精度/单精度自动嗅探。
- **CHARMM / NAMD DCD**: Fortran 头尾长度字节校验与 Unit Cell 对齐。
- **LAMMPS Dump**: 自动根据全局原子 ID 排序，消除并行区域分解空间乱序。
- **VASP XDATCAR**: 动态分数坐标瞬时晶胞投影。

### 2.3 体数据与电子密度 (Volumetric Scalar Fields)
- **Gaussian CUBE**: 包含原子与轨道索引的 3D 标量场，Bohr-to-Ångström 自动转换。
- **OpenDX (APBS)**: 连续介质静电势与溶剂可及性标量网格。
- **CCP4 / MRC**: 1024 字节冷冻电镜密度图，支持 Mode 0/1/2 与大小端自动嗅探。

---

## 3. 科学计算与渲染引擎验证 (Science & Rendering)
1. **Marching Cubes 等值面抽取**:
   - 256 状态边缘与三角剖分表。
   - 梯度中心差分法计算平滑表面法向量。
   - 正负阈值（HOMO/LUMO 轨道瓣）自适应生成。
2. **2D 体数据切片与色图**:
   - 正交 X / Y / Z 切片。
   - Viridis / Cool-Warm / Jet / Turbo / Grayscale 科学着色传递函数。
3. **OSC 光电材料科研分析**:
   - 分子分类器：共轭核心 (Core)、端基受体 (Endgroup)、增溶侧链 (Sidechain)。
   - 相域微观聚集度与晶相有序度评估。
   - 芳香环对骨架 $\pi-\pi$ 堆积识别（质心距离 $\le 4.2$ Å，二面角 $\le 20^\circ$）。
   - XVG 科学曲线数据解析与 CSV 导出。
4. **GPU 离屏渲染与视口捕获**:
   - 纯无头 Headless WGPU 环境驱动。
   - 球棍模型 (Ball & Stick)、VDW 空间填充模型、线条模型。
   - 1280x720 离屏渲染与真实落盘 `scene.png`。

---

## 4. 安全防护与极限边界 (Security & Robustness Boundaries)
1. **超长行攻击防御**: 100,000+ 字符无换行文本不得引起栈溢出或 OOM。
2. **非有限数值防御**: 坐标含有 NaN、$\pm\infty$ 必须结构化拒绝或安全忽略。
3. **体数据内存上限**: 超过 64,000,000 体素（约 256MB）请求立即拦截，杜绝拒绝服务攻击。
4. **选择语言 DSL 防御**: 递归深度超过 32 层（如嵌套括号）安全拦截。
5. **拓扑合法性校验**: 自动过滤自环键与越界原子索引。
6. **存储 CRC32 完整性**: `.mnov` / `.mproj` 项目归档损坏或哈希不匹配时安全报错。

---

## 5. 性能与大规模压力指标 (Performance & Scale Benchmarks)
- **真实 321,554 原子 PDB (YDW-PM6-FClFCl)**: 解析、GPU 上传与离屏渲染流畅通过。
- **1,000,000 (1M) 原子流式数据集**: 生成耗时在可控范围，1000 点随机抽样校验 100% 一致。
- **10,000,000 (10M) / 100,000,000 (100M) 分块索引**: 内存峰值 PrivateBytes 稳定受控于机器上限内。

---

## 6. 门禁闭环指令与准出条件 (Sign-Off Commands)
发布准出必须且仅能在以下指令全绿（Exit Code 0）时达成：
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
任何警告（Warnings）等同于错误（Errors），全部阻断发布。

---

## 7. P7-09 全量验收证据审查、单页功能覆盖与缺陷归零审计 (`verify_p7_09`)

### 7.1 缺陷归零状态（Defect Zero Gate）

| 缺陷等级 | 未解决数量 | 门禁要求 | 状态 |
| :--- | :---: | :---: | :---: |
| **Blocker** | **0** | `Blocker = 0` | **PASS** |
| **Critical** | **0** | `Critical = 0` | **PASS** |
| **High** | **0** | `High = 0` | **PASS** |
| **User-Visible Warning / External Prereq** | **4**（已全部写入用户可见说明） | 须具备清晰用户可见披露 | **ACCEPTED WITH DISCLOSURE** |

> **红色门禁规则（Red-Gate Rule）**：任意 `Blocker > 0`、`Critical > 0`、`High > 0`，或发布范围内任一任务处于 `FAILED` / `BLOCKED` 状态，均强制使 FinalGate 呈**红色（RED）**并阻断放行；严禁通过删改测试或跳过任务将红色变为绿色。

### 7.2 核验过程中检出并已彻底修复的真实缺陷清零记录

1. **GROMACS TRR XDR 头部解析缺陷 (`P6-05`)**：修复真实 `MDAnalysis`/`libmdaxdr` TRR 写出的 `slen = strlen + 1` 与 `xdr_string` 对齐偏移，经真实外部黄金轨迹验通。
2. **CHARMM DCD `icntrl` 布局与尾长度校验缺陷 (`P6-05`)**：修复 `DELTA`/`has_unit_cell`/`CHARMM version` 索引位与每条 Fortran 记录尾校验，经真实外部黄金轨迹验通。
3. **Marching Cubes 法向量坐标系缺陷 (`P6-09`)**：修复 `sample_fractional` 传入世界坐标（Å）而非分数网格坐标的问题，改为 `compute_gradient_normal_frac`。
4. **恶意超大计数字段 128 GB OOM DoS 漏洞 (`P7-02`)**：12,000 次 Fuzz 检出 `psf.rs` 等解析器直接按未受信任头计数预分配导致 OOM；已对 `psf/xyz/vasp/lammps/xdatcar/cube` 全面加固剩余字节检查与安全上限。
5. **`.mproj` 原子替换断电窗口与 Windows `\\?\` 路径比对缺陷 (`P7-05`)**：改为 `.mproj.tmp` → `sync_all()` → 反序列化校验 → `.mproj.bak` 备份旋转 → 原子重命名与断电自动回滚，并剥离 Windows verbatim 前缀。
6. **OSC 相界面跨周期边界（PBC）接触哈希格未回绕缺陷 (`P7-07`)**：修复 `phase_metrics_with_pbc` 空间网格索引未按周期盒 `rem_euclid` 回绕导致跨边界接触漏检的问题。
7. **进程级内存测试并行互扰缺陷 (`P7-07`)**：为 `molnova-bench` 进程级 `PrivateMemorySize64` 测试增加互斥串行锁，消除多线程交叉噪声。

### 7.3 单页功能覆盖矩阵与证据索引（截止 P7-09 审查基线：140 / 152 已核验 + P7-09 本项）

| 阶段 | 任务范围 | 核验状态 | 关键证据与审计报告 |
| :--- | :--- | :--- | :--- |
| **F0–F7** | 42 / 42 | **ALL VERIFIED** | `evidence/F0-01` .. `evidence/F7-03` |
| **P0** | 9 / 9 (`P0-01`..`P0-09`) | **PASS P0** | `evidence/P0-01` .. `evidence/P0-09` |
| **P1** | 14 / 14 (`P1-01`..`P1-14`) | **PASS P1** | `evidence/P1-01` .. `evidence/P1-14` |
| **P2** | 11 / 11 (`P2-01`..`P2-11`) | **PASS P2** | `evidence/P2-01` .. `evidence/P2-11` |
| **P3** | 14 / 14 (`P3-01`..`P3-14`) | **PASS P3** | `evidence/P3-01` .. `evidence/P3-14` |
| **P4** | 12 / 12 (`P4-01`..`P4-12`) | **PASS P4** | `evidence/P4-01` .. `evidence/P4-12` |
| **P5** | 14 / 14 (`P5-01`..`P5-14`) | **PASS P5** | `evidence/P5-01` .. `evidence/P5-14`, `docs/qa/science_validation.md` |
| **P6** | 12 / 12 (`P6-01`..`P6-12`) | **PASS P6** | `evidence/P6-01` .. `evidence/P6-12`, `docs/qa/format_compat_matrix.md` |
| **P7** | 8 / 9 + `P7-09` (`P7-01`..`P7-09`) | **AUDIT IN GATE** | `docs/qa/e2e.md`, `tests/fuzz/README.md`, `tests/stress/{gui_recovery,memory}.md`, `tests/security/malicious_inputs.md`, `docs/qa/final_benchmarks.md`, `docs/qa/science_validation.md`, `docs/ui/final_review.md`, `evidence/ui/` |
| **P8 & F8-05** | 即将进入发布打包阶段 | **PENDING** | 见 Phase P8（`P8-01`..`P8-10`）与最终放行门禁 `F8-05` |

### 7.4 用户可见已知告警与外部硬件前置条件（Accepted Warnings）

1. **未测操作系统与显卡 (`BLOCKED_EXTERNAL`)**：本地宿主机为 `Microsoft Windows 10 Pro (10.0.19045)` + `NVIDIA GeForce RTX 5060 Ti`（Vulkan）；`Windows 11`、`Intel Iris Xe`、`AMD 独立显卡` 尚未在真实外部物理机复测，已在 `docs/qa/final_benchmarks.md` 与 `docs/ui/final_review.md` 中诚实标注 `BLOCKED_EXTERNAL`，绝不冒充 PASS。
2. **科学方法边界披露**：蛋白二级结构启发式（`is_dssp = false`）与 OSC 接触面积代理（`is_heuristic_proxy = true`）均在 UI 与 CSV/文档中显式声明，不得当作 DSSP 定论或绝对物理表面积。
3. **100M 原子流式代理视图**：超大规模体系采用 `< 2 GiB` 进程 Private Bytes 预算的流式代理渲染（`StreamingProxyLOD`），精确坐标与测量均按需从磁盘/精确冷区读取，不伪称全量 1 亿逐原子驻留显存。
4. **未签名二进制与安装包工具说明**：本地无代码签名证书与 Inno Setup (`ISCC.exe`)，便携版明确声明未签名与 SHA-256 校验方式。

---

## 8. P8-08 最终质量证据包汇总（Release Quality Evidence Bundle）

- **Cargo 测试与代码质量**：全工作区 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace -- --test-threads=2` 全绿通过（零 Warning / 零 Error）。
- **原生 Release 指标（`P8-05`）**：`molnova.exe` = `10,831,360 B`（`10.33 MB < 50 MB`），`MolNova-portable.zip` = `4,687,635 B`（`4.47 MB`），3 轮真冷启动中位数 `1089.52 ms < 2000 ms`，321,554 原子 PDB 全链路加载渲染 `2766.2 ms`。
- **GPU / 内存 / UI / 安装实测汇总**：
  - GPU 基准（`P7-06`）：RTX 5060 Ti 1080p 320k (`1297.19 fps`) / 10M 代理 (`1567.15 fps`) / 100M 代理 (`1542.97 fps`)，100M 流式 CPU Private Bytes `< 2 GiB` 且无渐进泄漏（`P7-04`）。
  - UI 与可访问性（`P7-08`）：`evidence/ui/` 覆盖 1024×768 / 1440×900 / 1920×1080、DPI 100%/200%、中/英文、浅/深主题全部 5 组实测 GPU+egui 复合截图。
  - Windows 10 22H2 便携版 Smoke（`P8-06`）：Clean extract 打开 321,554 原子 PDB 与 69,110 原子 GRO 均通过像素非黑屏校验。
  - 外部前置缺口诚实标注：Windows 11 / Intel / AMD / WARP 标 `BLOCKED_EXTERNAL`，Inno Setup `ISCC.exe` 标 `BLOCKED_TOOL`；证据包总索引见 `evidence/final/QUALITY_EVIDENCE_INDEX.json`。


