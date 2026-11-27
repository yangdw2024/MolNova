# MolNova v4.2 最终发布质量报告与交付清单 (Final Delivery Report)

> **产品版本**: `MolNova v4.2` (`v4.2.0-rc.1`)  
> **构建目标**: `x86_64-pc-windows-msvc` · `rustc 1.99.1 (58cf8f9c3 2026-10-13)`  
> **宿主实测环境**: `Microsoft Windows 10 Pro (10.0.19045 / 22H2)` · `AMD Ryzen 7 9700X` · `15.1 GB RAM` · `NVIDIA GeForce RTX 5060 Ti (Vulkan, Driver 591.86)`  
> **子系统与签名状态**: Windows GUI Subsystem (`windows_subsystem = "windows"`, 双击无黑框)；**未签名（Unsigned）**原生构建产物，请通过 `SHA256SUMS.txt` 核验完整性。

---

## 1. 任务核验矩阵 (Task Verification Matrix)

> 状态严格与 `v5_blueprint/state/task_status.json` 自洽；未通过或未实测外部环境绝不伪标 PASS。

| 阶段标识 | 模块内容 | 核验进度 | 阶段门禁状态 | 验收凭证 |
| :--- | :--- | :---: | :---: | :--- |
| **F0** | 基础设施、诊断与 CLI 基线 | 4 / 4 | **VERIFIED** | `evidence/F0-*` |
| **F1** | 核心 SOA 结构与异步加载 | 8 / 8 | **VERIFIED** | `evidence/F1-*` |
| **F2** | WGPU 30 现代渲染与 egui 同窗合成 | 8 / 8 | **VERIFIED** | `evidence/F2-*` |
| **F3** | PDB/GRO 实测、GPU 拾取与精确测量 | 6 / 6 | **VERIFIED** | `evidence/F3-*` |
| **F4** | 桌面面板、工程存档与导出闭环 | 5 / 5 | **VERIFIED** | `evidence/F4-*` |
| **F5** | `.mnov` 外存分块与 10M/100M 流式 | 5 / 5 | **VERIFIED** | `evidence/F5-*` |
| **F6** | 轨迹、蛋白二级结构与 OSC 科学分析 | 3 / 3 | **VERIFIED** | `evidence/F6-*` |
| **F7** | 多格式结构/轨迹/体数据兼容与渲染 | 3 / 3 | **VERIFIED** | `evidence/F7-*` |
| **P0–P7** | 全量 95 项历史任务独立重验与缺陷清零 | 95 / 95 | **PASS P0–P7** | `evidence/P0-*` .. `evidence/P7-*` |
| **P8** | Release 构建、便携包、安装规范、指标、Smoke、UX、文档与 RC 冻结 | 10 / 10 | **PASS P8** | `evidence/P8-*` |
| **F8** | 全链路 E2E、打包、交付、稳定与最终不可绕过门禁 | 5 / 5 (`F8-05` 最终放行门禁) | **FINAL GATE (`F8-05`)** | `evidence/F8-*` |

---

## 5. F8-05 全产品最终不可绕过放行门禁清单（PASS / FAILED / BLOCKED_EXTERNAL）

| 门禁维度 | 状态 | 实测结论与真实工件/证据 |
| :--- | :---: | :--- |
| 全部前置任务核验（F0–F7, F8-01..04, P0–P8） | **PASS** | `151 / 151` 前置任务全部在 `state/task_status.json` 处于 `VERIFIED` 且具真实 `review_sha256` 与 `code_commit` |
| 全工作区 Rust 质量门禁 | **PASS** | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 退出 0 |
| Release 原生二进制与便携包 | **PASS (Unsigned)** | `molnova.exe` (`10,831,360 B`, SHA-256 `b609393dd950392c44a761f885ac217f8fc63a4e2a6f4fe6578705e455aac1bd`)；`MolNova-portable.zip` (`4,687,635 B`, SHA-256 `d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0`) |
| 真实大分子 PDB/GRO 与 10M/100M 流式 | **PASS** | 321,554 原子 PDB (`2.77 s` 冷启动加载渲染)、69,110 原子 GRO、10M/100M 流式代理 `< 2 GiB` Private Bytes 无泄漏 |
| 科研精度与外部 Oracle 审计 | **PASS** | `docs/qa/science_validation.md`（PBC 跨边界、Kabsch RMSD/RMSF、`MDAnalysis` XTC/TRR/DCD、OSC 参数与启发式边界） |
| Windows 10 22H2 + RTX 5060 Ti 实机 GUI/Smoke | **PASS** | `scripts/smoke.ps1` + `evidence/ui/`（1024/1440/1920, DPI 100/200%, 中/英文, 浅/深主题）全绿 |
| 失败项（FAILED） | **0 项** | 零 Blocker / Critical / High，删除关键截图、日志或 exe 时 `FinalGate::ready` 强制返回 `NOT_READY` |
| Inno Setup `Setup.exe` 安装包编译 | **BLOCKED_TOOL** | 本地缺少 `ISCC.exe`（`packaging/installer.iss` 已验通，便携版兜底就绪，绝不伪造 Setup.exe） |
| Windows 11 / Intel / AMD / WARP 真机矩阵 | **BLOCKED_EXTERNAL** | 当前宿主机为物理 Windows 10 + NVIDIA RTX 5060 Ti；其他 OS/GPU 需外部真机复测后签署 |
| Authenticode 代码签名 | **BLOCKED_EXTERNAL** | 无代码签名证书，便携包与关于窗口均如实声明“未签名” |

---

## 2. 产物清单与真实 SHA-256 完整性校验 (Release Artifacts & Checksums)

| 产物名称 | 路径 | 精确字节数 | SHA-256 校验码 | 状态 |
| :--- | :--- | ---: | :--- | :---: |
| `MolNova.exe` (Release GUI) | `target/release/molnova.exe` | `10831360` (`10.33 MB`) | `b609393dd950392c44a761f885ac217f8fc63a4e2a6f4fe6578705e455aac1bd` | **VERIFIED (Unsigned)** |
| `MolNova-portable.zip` | `dist/MolNova-portable.zip` | `4687635` (`4.47 MB`) | `d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0` | **VERIFIED (Unsigned)** |
| `Cargo.lock` | `Cargo.lock` | locked | `6e20fdc339ce4c0f06c0846cbdfadfa9d52ffe65000a28104db196cc4692376c` | **VERIFIED (`--locked`)** |
| `SHA256SUMS.txt` | `dist/SHA256SUMS.txt` | checksum ledger | 随便携包同目录分发 | **VERIFIED** |
| `MolNova-4.2.0-windows-x64-Setup.exe` | `packaging/installer.iss` | `N/A` | `N/A`（本地无 Inno Setup `ISCC.exe`） | **BLOCKED_TOOL** |

---

## 3. 实测性能与关键科学/压力验证汇总 (Verified Metrics)

- **真实 321,554 原子 PDB（`ydw-PM6-FClFCl.pdb`，SHA-256 `05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936`）**：
  - 原生 Release 端到端冷启动+解析+GPU 上传+1280×720 渲染：`2766.2 ms`（`docs/qa/release_metrics_raw.json`）。
  - 1920×1080 320k 全原子实测帧率：p50 `1297.19 fps` / p95 `1143.90 fps`（`docs/qa/final_benchmarks_raw.json`）。
- **冷启动与体积极限（`P8-05`）**：
  - 3 轮独立路径真冷启动中位数 `1089.52 ms`（最大值 `1114.04 ms`），满足 `< 2000 ms` 目标。
  - Release 主程序 `10.33 MB`，满足 `< 50 MB` 目标。
- **10M / 100M 超大规模流式代理与内存稳定性（`P7-04`, `P7-06`）**：
  - 10M / 100M 交替打开-渲染-关闭压力测试中 Windows 进程 `PrivateMemorySize64` 严格 `< 2 GiB` 且无渐进泄漏。
  - 100M 场景采用外存分块 `.mnov` + `StreamingProxyLOD`（250k 渲染实例预算），不冒充全量 1 亿逐原子驻留显存。
- **科研精度与安全加固（`P7-02`, `P7-05`, `P7-07`）**：
  - 12,000 组 Fuzz 消除了多解析器 128 GB OOM 隐患；`.mproj` 具备断电 `.mproj.bak` 自动回滚与路径穿越沙箱；跨周期性边界（PBC）距离/二面角/π–π 堆叠/OSC 接触网格经解析与 `MDAnalysis` 外部 oracle 核验通过。

---

## 4. 运行入口、复现脚本与已知外部前置缺口 (Entrypoints & Known Gaps)

### 4.1 推荐运行与验证入口
```powershell
# 1. 可复现 --locked Release 构建与资源归档
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-release.ps1 -SkipPackaging
# 2. 生成纯净便携包与 SHA-256 清单
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package-portable.ps1
# 3. 执行 Windows 便携版全流程 Smoke 验证
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/smoke.ps1
# 4. 执行全工作区质量门禁
cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace -- --test-threads=2
```

### 4.2 已知限制与外部前置条件（绝不隐瞒或伪标 PASS）
1. **Windows Installer 编译 (`BLOCKED_TOOL`)**：本地构建机未安装 Inno Setup 6 (`ISCC.exe`)，`Setup.exe` 与干净虚拟机安装/升级/卸载需安装 `winget install JRSoftware.InnoSetup` 后在外部 VM 复测；便携版 `dist/MolNova-portable.zip` 已完整验收可直接使用。
2. **未测操作系统与显卡 (`BLOCKED_EXTERNAL`)**：本地宿主机为物理 Windows 10 22H2 + NVIDIA GeForce RTX 5060 Ti；`Windows 11 24H2`、`Intel Iris Xe / Arc`、`AMD 显卡` 与纯 `WARP` 宿主机需在外部目标机运行 `scripts/smoke.ps1` 后补充签署。
3. **代码签名**：本构建未进行 Authenticode 代码签名，请通过 `dist/SHA256SUMS.txt` 校验文件完整性。
4. **最终汇报门禁**：本交付清单按 `P8-10` 契约准备就绪，正式向用户汇报完整产品完成前将严格执行并等待最终不可绕过门禁 `F8-05` 全部通过。
