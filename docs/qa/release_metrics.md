# P8-05 Release 冷启动、文件加载与包体积实测验收报告（Release Metrics）

> **任务编号**: `P8-05`  
> **原始数据溯源**: `docs/qa/release_metrics_raw.json`  
> **测试脚本**: `scripts/bench.ps1`（严格仅测量 `--release --locked` 原生二进制，绝不以 Debug 或热启动替代冷启动）  
> **构建目标与工具链**: `x86_64-pc-windows-msvc` · `rustc 1.99.1 (58cf8f9c3 2026-10-13)`  
> **测试环境**: `Microsoft Windows 10 Pro (10.0.19045)` · `AMD Ryzen 7 9700X 8-Core Processor` · `15.1 GB RAM` · `NVIDIA GeForce RTX 5060 Ti (Vulkan, Driver 591.86)`

---

## 1. 冷启动实测（≥3 次独立路径真冷启动，区分杀毒首扫）

每次测量均将 `target/release/molnova.exe` 复制至全新唯一临时目录再启动并完成完整 Vulkan GPU 探测退出：

| 轮次 | 杀毒缓存状态 | 实测耗时 (ms) | 目标上限 (ms) | 结论 |
| :---: | :--- | ---: | ---: | :---: |
| Run 1 | `cold_first_scan_unique_path`（首次扫描路径） | `1114.04` | `< 2000` | **PASS** |
| Run 2 | `fresh_unique_path_post_av_warm` | `1089.52` | `< 2000` | **PASS** |
| Run 3 | `fresh_unique_path_post_av_warm` | `1083.83` | `< 2000` | **PASS** |
| **中位数 / 最大值** | **3 轮汇总** | **`1089.52` / `1114.04`** | **`< 2000`** | **PASS** |

---

## 2. 真实 321,554 原子 PDB 端到端加载与 1280×720 渲染实测

| 输入文件 | 源文件 SHA-256 | 原子数 | 分辨率 | 端到端耗时（冷启动+解析+GPU上传+渲染落盘） |
| :--- | :--- | ---: | :---: | ---: |
| `ydw-PM6-FClFCl.pdb` | `05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936` | `321554` | `1280x720` | **`2766.2 ms`** (`2.77 s`) |

---

## 3. 二进制与发行包体积精确记录（Exact Bytes & SHA-256）

| 工件 | 路径 | 精确字节数 (Bytes) | 体积 (MB) | 目标上限 | SHA-256 | 状态 |
| :--- | :--- | ---: | ---: | :--- | :--- | :---: |
| **Release 主程序** | `target/release/molnova.exe` | **`10831360`** | **`10.33`** | `< 50 MB` (`52428800 B`) | `b609393dd950392c44a761f885ac217f8fc63a4e2a6f4fe6578705e455aac1bd` | **PASS** |
| **便携版压缩包** | `dist/MolNova-portable.zip` | **`4687635`** | **`4.47`** | 另列记录 | `d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0` | **PASS** |
| **Windows 安装包** | `dist/MolNova-4.2.0-windows-x64-Setup.exe` | `N/A` | `N/A` | 另列记录 | `N/A`（本地无 `ISCC.exe`） | **BLOCKED_TOOL** |

---

## 4. 同硬件旧版性能对比说明（诚实声明）

- **状态**: **`BLOCKED_BASELINE`**
- 本地测试宿主机未安装历史 v3 / Python-PyQt 旧版编译产物，因此无法在同一磁盘与显卡上执行客观并排计时；本文档完整记录当前原生 Rust Release 基线与全部 SHA-256 哈希，不臆造旧版加速倍数。

---

## 5. 复现命令

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/bench.ps1
cargo test -p molnova-app --test verify_f8_02 verify_p8_05
```
