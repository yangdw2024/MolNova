# P7-08 UI 人工核验与可访问性最终审查报告（Final UI & Accessibility Review）

> **任务编号**: `P7-08`  
> **测试宿主环境**: `Microsoft Windows 10 专业版 (10.0.19045)` · AMD Ryzen 7 9700X · NVIDIA GeForce RTX 5060 Ti (Vulkan)  
> **视觉证据目录**: `evidence/ui/`  
> **独立测试标识**: `verify_p7_08`（位于 `tests/workspace/verify_p3.rs`）

---

## 1. 审查标准与环境基线（Windows 10 vs Windows 11 诚实覆盖声明）

| 目标操作系统 | 状态 | 说明 |
| :--- | :--- | :--- |
| **Windows 10 Pro (10.0.19045 / 22H2)** | **VERIFIED** | 本地物理宿主机完成全部 DPI/分辨率/双语/浅深主题真实 GPU + egui 复合渲染、字体加载与对话框可操作性核验 |
| **Windows 11 (22H2/23H2/24H2)** | **BLOCKED_EXTERNAL** | 当前自动化测试宿主机为物理 Windows 10（无独立 Windows 11 物理机或虚拟机）；绝不伪造 Windows 11 PASS，需在外部 Windows 11 宿主机上复跑 `cargo test -p molnova-app --test verify_p3 verify_p7_08` 后签署 Windows 11 PASS |

### 逐面板布局 Token 与交互核验清单

| UI 面板模块 | DPI 100%/200% 对齐与滚动 | 快捷键/焦点隔离 | 禁用态与错误提示 | 结论 |
| :--- | :--- | :--- | :--- | :---: |
| **顶部菜单栏 (File Menu)** | 顶栏固定高度、无裁切 | 指针悬停不穿透 3D 视口 | 缺失/损坏文件弹窗可复制路径 | **PASS** |
| **左侧结构树 (Structure Tree)** | 虚拟滚动支持千万级行、折叠流畅 | 滚轮隔离不触发相机缩放 | 空场景显示就绪提示 | **PASS** |
| **着色与表现 (Rendering Panel)** | BallStick/VDW/Line/Points 完整展示 | 控件聚焦不触发单键快捷键 | 无键 GRO 显示显式提示 | **PASS** |
| **高级选择语言 (Selection Panel)** | 输入框宽幅折行、支持引号与负残基号 | 文本编辑焦点屏蔽 `R/T/S/P/F/=` | 语法/注入错误带列号提示 | **PASS** |
| **几何测量面板 (Measurement)** | 距离/角度/二面角及 PBC 开关清晰 | 面板点击不误拾取原子 | 退化几何显式报错不输出 0/NaN | **PASS** |
| **时间轴控制面板 (Timeline)** | 播放/步进/首尾帧按钮无挤压 | 滑块拖动隔离 3D 旋转 | 0 帧与失配轨迹安全拒绝 | **PASS** |
| **OSC 材料分析 (OSC Panel)** | 参数与结果分区可滚动 | 输入框隔离视口快捷键 | 未导入给受体标签规则前**保持禁用** | **PASS** |
| **体数据面板 (Volume Panel)** | 等值面阈值/切片轴向/色图完整可见 | 滑块交互不穿透相机 | 体数据半透明渲染不劫持原子拾取 | **PASS** |

---

## 2. 分辨率 / DPI / 语言 / 浅深主题实测截图矩阵（`evidence/ui/`）

| 截图产物 | 分辨率 | DPI 缩放 | 逻辑视口 | 语言 | 主题 | 核验结论 |
| :--- | :--- | :---: | :---: | :---: | :---: | :--- |
| `evidence/ui/1024x768_dpi100_zh_dark.png` | `1024×768` | `100%` | `1024×768` | `zh-CN` | Dark | **PASS** — 顶栏/侧栏/状态栏与 3D 视口无重叠，中文无豆腐块 |
| `evidence/ui/1440x900_dpi100_zh_light.png` | `1440×900` | `100%` | `1440×900` | `zh-CN` | Light | **PASS** — 浅色主题对比度清晰，按钮/输入框边界可读 |
| `evidence/ui/1920x1080_dpi100_en_dark.png` | `1920×1080` | `100%` | `1920×1080` | `en-US` | Dark | **PASS** — 全英文文案对齐无截断、无缺失 key |
| `evidence/ui/1920x1080_dpi200_zh_dark.png` | `1920×1080` | `200%` | `960×540` | `zh-CN` | Dark | **PASS** — 高 DPI 下关键对话框与面板保持在可视区内不被裁切 |
| `evidence/ui/1440x900_dpi100_en_light_dialog.png` | `1440×900` | `100%` | `1440×900` | `en-US` | Light | **PASS** — 打开文件与错误恢复模态框完全可见且可关闭/复制 |

---

## 3. 逐项人工核验与可访问性检查表

1. **逐面板布局与 Token 一致性**
   - 顶部菜单栏（`top_menu_bar`）、工具栏（`top_toolbar`）、底部状态栏（`bottom_status_bar`）与侧边控制面板均由 `egui::Panel` 声明式布局驱动，最小分辨率 `1024×768` 与高 DPI `1920×1080@200%`（逻辑 `960×540`）下所有对话框与按钮不被裁切出视口。
   - 全部状态告警除颜色外均附带显式文本状态码（`StatusSnapshot::collect_alerts`），不单独依赖色相表达状态。
2. **快捷键与焦点冲突核验**
   - 视口快捷键（`R`/`T`/`S`/`P`/`=`/`F`）互不冲突且各自映射唯一 `ViewportAction`。
   - 当焦点位于文本输入框（如选择 DSL、宏控制台、文件对话框）或指针悬停在 UI 面板时，`InputRouter` 屏蔽单键视口快捷键并阻断滚轮/拖拽穿透至 3D 相机。
3. **字体许可、中文渲染与文本可复制性**
   - 运行时通过 `install_cjk_fallback_fonts` 动态加载操作系统自带 CJK 字体（Windows 下优先 `C:\Windows\Fonts\msyh.ttc`），仓库与发布包 `assets/` 目录**严禁捆绑任何未经许可的商业/系统字体文件**（`contains_bundled_font_files == false`）。
   - 长文件路径与错误消息经 `wrap_error_preserving_path` 安全折行，保留 100% 原始路径字符供用户复制与诊断。
4. **未完成/前置未满足功能禁用原则**
   - 撤销/重做按钮在命令栈为空时以 `add_enabled(false, ...)` 显式禁用。
   - OSC 分析面板在未导入有效给体/受体分类映射规则（`OscLabelMapping`）前保持禁用状态并显示显式提示，绝不以 Enabled 假装可用或按元素猜测。
   - 硬件缺失扩展（`TIMESTAMP_QUERY` / `FLOAT32_FILTERABLE`）在设备诊断面板中安全标灰降级。

---

## 4. 验收复现命令

```powershell
cargo test -p molnova-app --test verify_p3 verify_p7_08
```
