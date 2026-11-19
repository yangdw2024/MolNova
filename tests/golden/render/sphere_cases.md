# MolNova Ray-Cast Impostor Sphere Golden Test Cases (P0-08)

## 1. 管线与着色器契约 (Shader & Pipeline Contract)
- **Shader**: `crates/molnova-render/src/shaders/sphere.wgsl`
- **实例化机制**: View-facing billboard quad (2 个三角形 / 6 顶点索引无顶点缓冲实例化)
- **片段求解**: 精确射线-球面求交 (Ray-Sphere Intersection)，计算最近正根 `t`、世界空间法线 `N`、Blinn-Phong 光照与真实 `@builtin(frag_depth)` 写入深度缓冲。

## 2. 核心验证场景 (Golden Cases)
1. **交错双球深度遮挡 (Intersecting Spheres Occlusion)**:
   - 红色/碳球与蓝色/氮球在空间中部分交叠。
   - 无论从正向 (`+Z`) 还是反向 (`-Z`) 相机视角观察，交界处必须呈现平滑的圆弧交线，近处像素严格遮挡远处像素，无 Z-fighting。
2. **多尺度原子渲染 (1 / 10 / 100k Atoms)**:
   - 单原子、10 原子分子团及 100,000 原子大体系均能通过 GPU 实例化在单次 DrawCall 内完成正确渲染。
3. **边界与异常退化保护 (Boundary & Degenerate Cases)**:
   - **半径为 0 (`radius <= 0.0`)**: 安全丢弃或跳过，不产生 `NaN` 或黑屏。
   - **相机进入球体内部 / Near Plane 穿球**: 判别式与根裁剪逻辑保证不出现除零或无限深度溢出。
