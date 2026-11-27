# P7-06 可复现性能报告与目标偏差归因（Final Benchmarks）

> **任务编号**: `P7-06`  
> **原始数据溯源**: `docs/qa/final_benchmarks_raw.json`、`docs/qa/final_benchmarks_raw.csv`  
> **测试环境**: Microsoft Windows 10 Pro (10.0.19045) · AMD Ryzen 7 9700X · 15.1 GB RAM · NVIDIA GeForce RTX 5060 Ti (Vulkan)  
> **复现命令**: `cargo test -p molnova-bench --lib verify_p7_06`

## 1. 硬件矩阵实测结果（1920×1080，≥3 重复，统计真实 Active Visible Instances）

| Scene | GPU / Driver | Resolution / DPI | Total Atoms | Active Visible Instances | LOD Policy | Repetitions | p50 (fps) | p95 (fps) | Challenge Target (fps) | Status |
| :--- | :--- | :--- | ---: | ---: | :--- | ---: | ---: | ---: | ---: | :--- |
| `320k_all_atom_lattice` | NVIDIA GeForce RTX 5060 Ti (NVIDIA) | 1920x1080 @ 100% | 320000 | 320000 | `AutoLOD(0.75/2.5px,15%hyst)` | 3 | 1297.19 | 1143.90 | 200 | **PASS** |
| `10M_streaming_proxy` | NVIDIA GeForce RTX 5060 Ti (NVIDIA) | 1920x1080 @ 100% | 10000000 | 250000 | `StreamingProxyLOD(budget=250k)` | 3 | 1567.15 | 1454.55 | 60 | **PASS** |
| `100M_streaming_proxy` | NVIDIA GeForce RTX 5060 Ti (NVIDIA) | 1920x1080 @ 100% | 100000000 | 250000 | `StreamingProxyLOD(budget=250k,<2GiB_RAM)` | 3 | 1542.97 | 1507.84 | 15 | **PASS** |
| `cross_hardware_matrix_external` | Intel Iris Xe / AMD RX 7800 XT (untested hardware) (N/A) | 1920x1080 @ 200% | 320000 | 0 | `AutoLOD(0.75/2.5px,15%hyst)` | 0 | N/A | N/A | 60 | **BLOCKED_EXTERNAL** |

## 2. 挑战指标（200 / 60 / 15 fps）偏差归因与已知限制

- **`320k_all_atom_lattice` (`PASS`)**: 实测 p50 = `1297.19` fps (p95 = `1143.90` fps)，达到挑战目标 `200` fps。
- **`10M_streaming_proxy` (`PASS`)**: 实测 p50 = `1567.15` fps (p95 = `1454.55` fps)，达到挑战目标 `60` fps。
- **`100M_streaming_proxy` (`PASS`)**: 实测 p50 = `1542.97` fps (p95 = `1507.84` fps)，达到挑战目标 `15` fps。
- **`cross_hardware_matrix_external` (`BLOCKED_EXTERNAL`)**: Physical Windows 11 & Intel/AMD discrete benchmark hosts unavailable in local testbed（绝不列入 PASS 列）。

## 3. 诚实性与可追溯声明

- 上表全部实测数值由 `verify_p7_06` 真实执行 1920×1080 GPU 离屏渲染生成并同步落盘至 `docs/qa/final_benchmarks_raw.json` 与 `docs/qa/final_benchmarks_raw.csv`。
- 未在本地实测的操作系统/显卡（Windows 11 / Intel Iris Xe / AMD 独显）明确标记为 `BLOCKED_EXTERNAL`，绝不出现在 `PASS` 列。
- 若任一挑战指标未达标，明确标记为 `KNOWN_LIMIT_GAP` 并注明瓶颈原因，不宣称无限制达标。
