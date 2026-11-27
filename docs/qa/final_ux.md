# P8-07 崩溃恢复与用户体验最终演练审查报告（Final UX Audit）

> **任务编号**: `P8-07`  
> **演练测试标识**: `verify_p8_07`（位于 `tests/e2e/final_delivery.rs`）  
> **实测视觉证据**: `evidence/P8-07/scene.png`（1280×720 中文默认界面 + 分子 3D 复合渲染）

---

## 1. 演练核验清单

| 核验项 | 验收标准 | 演练状态 | 证据 |
| :--- | :--- | :---: | :--- |
| 默认中文引导与帮助可见 | `Locale::ZhCn` 为默认语言，菜单/工具栏/帮助文案无缺失 key、无乱码 | **PASS** | `verify_p8_07`, `evidence/P8-07/scene.png` |
| 全链路 `first-run→open→edit→measure→save→reopen→export→close` | 8 步无阻塞闭环执行，数据与工程往返一致 | **PASS** | `verify_p8_07` |
| 损坏/缺失文件恢复且不丢现有工程 | 报错可读、无 Rust 调试堆栈（无 `panicked at`/`stack backtrace`），旧场景指针与相机 100% 保留 | **PASS** | `verify_p8_07` |
| 断电残留 `.mproj.tmp` 自动清理与回滚 | 旧 `.mproj` 完好可重新加载 | **PASS** | `verify_p8_07`, `verify_p7_05` |
| 在途加载任务可取消并干净关闭 | `cancel_load()` 即时解除等待状态，无僵尸句柄或崩溃 | **PASS** | `verify_p8_07` |

---

## 2. 测试人员独立复核说明（诚实披露）

- 当前无人值守交付环境下由自动重放演练脚本（`verify_p8_07` + `docs/release/ux_storybook.md`）完成了全链路自动化重放、故障注入与真实 1280×720 GPU+egui 渲染截图采集。
- **外部人工盲测建议**：本交付环境为单机自动化流程，尚未有独立非编码测试人员参与现场人工盲测；建议在正式对外公开发布前，由外部科研用户参照 `docs/release/ux_storybook.md` 复核一轮桌面交互体验。
