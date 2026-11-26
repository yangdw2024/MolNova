# Benchmark Protocol — MolNova 性能基准与内存门槛规范 (P4-11)

## 1. 标准测试场景规模

| 场景等级 | 标称原子数 | 渲染/加载路径 | 典型目标 FPS（DiscreteHighEnd Tier） |
| --- | --- | --- | --- |
| Small | 1,000 | 全量精确 | 功能校验 |
| Medium | 320,000（含真实 `ydw-PM6-FClFCl.pdb` 321,554） | 全量 GPU 实例 | ≥ 200 fps |
| Large | 10,000,000 | 分块流式 + 八叉树 + LOD 代理 | ≥ 60 fps |
| Extreme | 100,000,000 | `.mnov` 核外流式 + GPU tile 缓存 + LOD 代理 | ≥ 15 fps |

## 2. 固定测试配置（严禁漂移）

- **固定分辨率**：`1920x1080`
- **VSYNC**：关闭（`vsync = false`），避免刷新率封顶扭曲真实帧耗时
- **相机与视角**：固定 `fit_bounds` 全景/标准预设视角；**严禁挑选仅包含 1% 原子的局部视角却宣称 100M 逐原子高精度 FPS**（若 `claims_full_precision_all_atoms = true`，`visible_instances` 必须 ≥ `total_scene_atoms * 50%`，否则校验器直接拒绝）。
- **LOD 配置**：必须显式记录 `lod_policy`（例如 `AutoLOD(0.75/2.5px,15%hyst)` 或 `StreamingProxyLOD(budget=...)`）。
- **缓存冷热区分**：所有基准必须分别标注 `Cold`（首次磁盘流式读取）与 `Warm`（缓存驻留），且每个场景 `repetitions >= 3`。

## 3. 必备报告字段（缺任一项视为 FAIL）

每份 JSON / Markdown 基准报告必须包含以下全部可机检字段：

- `input_hash`（源数据或确定性种子哈希）
- `adapter`（真实 GPU 适配器型号，例如 `NVIDIA GeForce RTX 5060 Ti`，以及 `device_type` / `gpu_tier`）
- `resolution`（必须 `[1920, 1080]`）
- `lod_policy`（明确 LOD 阈值、滞回与代理预算）
- `cache_warmth`（`Cold` / `Warm`）与 `repetitions`（`>= 3`）
- `fps_p50`、`fps_p95`、`frame_p50_ms`、`frame_p95_ms`
- `visible_instances` 与 `total_scene_atoms`
- `private_bytes_peak`、`working_set_bytes`、`vram_bytes`（**Windows Private Bytes 独立记录，不得与 Working Set 混淆**）

## 4. GPU Tier 条件帧率判定表

| GPU Tier | 320k 目标 FPS | 10M 目标 FPS | 100M 目标 FPS |
| --- | --- | --- | --- |
| `DiscreteHighEnd`（如 RTX 5060 Ti / 40xx） | 200 | 60 | 15 |
| `DiscreteMid` | 120 | 45 | 15 |
| `Integrated` | 60 | 24 | 10 |
| `SoftwareFallback` | 1（仅功能验证） | 1 | 1 |

## 5. 内存硬门槛

- **100M 流式场景 CPU Private Bytes 峰值 `< 2 GiB`（`2,147,483,648` 字节）方可 PASS**。
- `Working Set` 与 `VRAM` 单独记录用于容量规划，不替代 `Private Bytes` 判定。

## 6. 严禁事项

1. 禁止把估算值（estimated）写成实测值（measured）。
2. 禁止在 `debug` 构建下宣称最终生产性能达标（发布性能报告必须使用 `--release` 构建）。
3. 禁止忽略后台重负载进程或未记录 GPU 适配器型号/驱动版本。
4. 禁止用仅显示 1% 原子的空旷视角冒充 100M 逐原子高精度帧率。
