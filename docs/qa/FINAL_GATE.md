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
