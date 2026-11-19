# ADR-0001: MolNova v4.0 性能与渲染契约 (Performance & Rendering Contract)

## 1. 状态与决策
- **状态**: 已采纳 (Accepted)
- **目标平台**: Windows 10/11 x86_64 (`x86_64-pc-windows-msvc`), WGPU Vulkan / Direct3D 12

## 2. 性能与内存硬性指标
1. **320k 原子级实时交互**: 真实体系 (`ydw-PM6-FClFCl.pdb`, 321,554 原子) 在 1920x1080 离屏/窗口渲染下，`p95` 帧时间必须低于 `16.67 ms` (稳定 >= 60 FPS)。
2. **1M / 10M / 100M 确定性流式扩展**: 内存模型采用 Structure-of-Arrays (SoA) 布局，严禁为每个原子分配独立堆对象；320k 体系进程私有内存 (`PrivateBytes`) 必须严格低于 `2 GB`。
3. **零伪造门禁**: 所有基准测试必须输出真实机器信息、GPU 适配器名称、真实采样帧率与内存占用；无物理 GPU 时标记 `BLOCKED_HARDWARE`，严禁伪造数据。
