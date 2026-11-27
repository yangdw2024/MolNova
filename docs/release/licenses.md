# MolNova v4.2 开源许可、发行资产与隐私声明（Licenses & Compliance）

> **产品名称**: `MolNova v4.2`  
> **语义化版本**: `4.2.0`  
> **主许可协议**: MIT License  
> **签名状态**: 未签名（Unsigned native build；严禁伪造签名，请以 `SHA256SUMS.txt` 校验）  
> **网络与遥测政策**: 默认完全离线启动、零网络请求、崩溃日志仅保存在用户本地目录（`%APPDATA%\MolNova\logs` / `%LOCALAPPDATA%\MolNova\logs`），绝不自动上传。

---

## 1. 发行资产清单与许可核对（与 `assets/` 100% 一致）

| 发行资产路径 | 用途 | 许可与来源 | 备注 |
| :--- | :--- | :--- | :--- |
| `assets/app_icon.ico` | Windows 多尺寸应用图标（16/32/64px） | MIT (MolNova Team 原创生成) | 无第三方受限素材 |
| `assets/branding/molnova_logo.svg` | MolNova v4.2 矢量品牌徽标 | MIT (MolNova Team 原创绘制) | 无第三方受限素材 |
| `assets/branding/BRAND_MANIFEST.json` | 品牌与合规元数据清单 | MIT (MolNova Team) | 标记 `legacy_qt_python_assets: false` |
| `assets/i18n/zh-CN.json` | 默认简体中文界面本地化词典 | MIT (MolNova Team) | 无硬编码外部版权文案 |
| `assets/i18n/en-US.json` | 英文界面本地化词典 | MIT (MolNova Team) | 与 `zh-CN.json` 键名 1:1 对齐 |

> **合规红线核查**：
> - **零旧 Qt / PyQt / PySide / Python / Conda 资源**：纯原生 Rust 发行包未捆绑任何旧版 Qt 或 Python 运行时及其许可负担。
> - **零未授权系统字体**：运行时动态探测本地操作系统自带 CJK 字体（如 `msyh.ttc`），发布包绝不复制或分发任何商业/系统字体文件。

---

## 2. 核心第三方 Rust 依赖开源许可清单（溯源 `Cargo.lock`）

| 依赖名称 | 开源许可协议 | 角色说明 |
| :--- | :--- | :--- |
| `wgpu` (30.0.1) | MIT OR Apache-2.0 | 跨平台现代 GPU 渲染（Vulkan / DX12） |
| `egui` / `egui-wgpu` / `egui-winit` (0.37.0) | MIT OR Apache-2.0 | 原生即时模式桌面 GUI 框架与合成器 |
| `winit` (0.30.13) | Apache-2.0 | 原生 Windows 窗口、高 DPI 与输入事件循环 |
| `nalgebra` (0.33) | Apache-2.0 | 3D 向量矩阵运算与 Kabsch SVD 刚体对齐 |
| `rayon` (1.10) | MIT OR Apache-2.0 | 多核 CPU 数据并行解析与科学计算 |
| `serde` / `serde_json` (1.0) | MIT OR Apache-2.0 | `.mproj` 工程会话、用户偏好与诊断 JSON 序列化 |
| `thiserror` (2.0) / `anyhow` (1.0) | MIT OR Apache-2.0 | 结构化错误域与可恢复诊断上下文 |
| `tracing` / `tracing-subscriber` (0.1 / 0.3) | MIT | 本地结构化日志输出 |
| `png` / `bytemuck` | MIT OR Apache-2.0 | 高分辨率 PNG 截图导出与 GPU 零拷贝实例缓冲打包 |

---

## 3. 使用条款与本地崩溃日志说明

1. **离线可用性**：启动、加载分子、渲染、科学计算与导出全程无需互联网连接，不会因断网而阻塞。
2. **本地崩溃与诊断日志**：日志目录默认位于 `%APPDATA%\MolNova\logs`（可在「关于 MolNova v4.2」对话框直接查看并复制路径），用户可自行查看或删除。
3. **验证命令**：`cargo test -p molnova-app --lib verify_p8_04`
