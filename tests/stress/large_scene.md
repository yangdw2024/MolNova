# Large Scene Stress & Long-Run Recovery Spec (P4-12 · 100M 场景)

## 1. 目标与覆盖范围

验证 MolNova 在 100M 原子核外流式架构下的长时交互稳定性、资源彻底释放与异常恢复能力：

1. **可重放 30 分钟交互脚本 (`ReplayEventScript`)**：确定性种子驱动的 Orbit / Zoom / SelectAtom / QueryRange / OpenClose / DeviceLost 事件序列，可序列化为 JSON 并在任意测试机完整复现。
2. **100 次完整打开/关闭循环 (`open_close_cycles = 100`)**：每次关闭后 CPU 三池缓存（`TieredTileCache`）与 GPU 分块缓存（`GpuTileCache`）驻留字节均须严格归零，且对每轮内存采样执行最小二乘线性回归（OLS `memory_slope_bytes_per_step`），确认无递增内存泄漏趋势。
3. **Tile Churn 与低显存策略**：记录累计 `tile_churn_total`；当显存不足或触发超时/降级时切换至 `LowVramFallbackPolicy::StablePointsProxy`（稳定点/代理模式），**绝不降低 100M 场景的逻辑原子总数、空间查询或选择集准确性**。
4. **Device Lost / 超时恢复**：模拟 GPU 设备丢失后调用 `GpuTileCache::on_device_lost()` 释放旧句柄，再从本地 `.mnov` 磁盘缓存执行 `rebuild_from_disk_cache()` 重建可见块，记录恢复事件且不得引发驱动崩溃。

## 2. 判定门槛

| 指标 | PASS 条件 |
| --- | --- |
| 打开/关闭循环次数 | `open_close_cycles >= 100` |
| 内存斜率（OLS） | `memory_slope_bytes_per_step <= max_allowed_slope`（关闭后驻留斜率 `0.0`） |
| Device Lost 恢复 | `device_rebuilds_succeeded == device_lost_events`，无驱动崩溃 |
| 100M 查询与选择 | `AtomId(0)` / `AtomId(50_000_000)` / `AtomId(99_999_999)` 二分定位与选择集完全可用 |

## 3. 硬件诚实性约束

- 若目标机无可用硬件 GPU 或显存不满足长时实测，必须按实记录 `BLOCKED_HARDWARE` 阻断证据，严禁伪造 30 分钟实测日志。
- 自动化门禁测试 `verify_p4_12` 在当前真实 Vulkan GPU（`RenderContext::probe_headless()`）上执行 100 次真实开合循环、设备丢失磁盘重建、100M 目录查询/选择与 OLS 斜率门槛验证。
