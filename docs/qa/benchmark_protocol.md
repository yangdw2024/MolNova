# Benchmark Protocol — 性能基准测试规范

## 测试场景

| 场景 | 原子数 | 用途 |
|------|--------|------|
| Small | 1,000 | 功能正确性验证 |
| Medium | 320,000 | 旧版兼容基准 |
| Large | 10,000,000 | 亿级路径验证 |
| Extreme | 100,000,000 | 目标上限测试 |

## 测量指标

### 渲染性能
- **fps**: 每秒帧数（p50/p95）
- **frame time**: 单帧渲染时间（ms）
- **gpu time**: GPU 渲染时间（如果可用）

### 内存
- **Private Bytes**: 进程私有内存
- **Resident Set**: 物理内存占用
- **GPU memory**: 显存占用（如果可用）

### 启动
- **cold start**: 从启动到主窗口显示
- **load time**: 文件加载完成时间

## 测试环境

- CPU: AMD Ryzen 7 9700X (8核16线程)
- RAM: 16 GB
- GPU: 待确认（BLOCKED_HARDWARE）
- OS: Windows 11

## 报告格式

```
Scenario: 320k atoms, ball&stick
- fps: 142.3 (p50), 138.7 (p95)
- frame time: 7.03ms (p50)
- memory: 128 MB
- load time: 0.42s
```

## 禁止事项

- 禁止把 estimated 写成 measured
- 禁止在 debug 模式下跑性能测试
- 禁止忽略背景进程影响
