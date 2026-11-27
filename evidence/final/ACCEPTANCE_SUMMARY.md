# MolNova v4.2 最终验收汇总与状态自洽账本（Acceptance Summary — `P8-10`）

> **任务编号**: `P8-10`  
> **RC 版本**: `v4.2.0-rc.1`  
> **未消除 Blocker / Critical / High 缺陷数**: `0 / 0 / 0`  
> **隐私与安全状态**: 零私有账号/凭据泄露、零旧 Qt/Python 依赖、零未授权捆绑字体

---

## 1. 全阶段验收状态自洽核对

- **F0–F7（42 项强制修复任务）**: `42 / 42 VERIFIED`
- **P0–P7（95 项全量重验任务）**: `95 / 95 VERIFIED`（`PASS P0` .. `PASS P7`）
- **P8（10 项发布验收任务）**: `P8-01` .. `P8-09` 已 `VERIFIED`，`P8-10` 正在本轮门禁验证
- **F8（5 项终验与放行门禁）**: `F8-01` .. `F8-04` 已 `VERIFIED`，`F8-05` 待 `P8-10` 通过后立即执行（在 `F8-05` 通过前不向用户宣称全门禁完成或索要最终确认）

---

## 2. 核心工件 SHA-256 交叉一致核对表

| 工件 | 预期/实测 SHA-256 | 交叉引用位置 |
| :--- | :--- | :--- |
| `target/release/molnova.exe` (`10831360 B`) | `b609393dd950392c44a761f885ac217f8fc63a4e2a6f4fe6578705e455aac1bd` | `dist/SHA256SUMS.txt`, `docs/qa/release_metrics_raw.json`, `docs/release/RELEASE_MANIFEST.json`, `docs/release/FINAL_DELIVERY.md` |
| `dist/MolNova-portable.zip` (`4687635 B`) | `d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0` | `dist/SHA256SUMS.txt`, `packaging/portable_manifest.json`, `docs/release/RELEASE_MANIFEST.json`, `docs/release/FINAL_DELIVERY.md` |
| `Cargo.lock` | `6e20fdc339ce4c0f06c0846cbdfadfa9d52ffe65000a28104db196cc4692376c` | `docs/release/RELEASE_MANIFEST.json`, `docs/release/FINAL_DELIVERY.md` |

---

## 3. 外部阻塞项与所需外部资源清单（Honest Gap Ledger）

| 阻塞项 | 分类 | 当前替代/兜底方案 | 消除所需外部资源 |
| :--- | :---: | :--- | :--- |
| Inno Setup `Setup.exe` 编译 | `BLOCKED_TOOL` | `packaging/installer.iss` 规范已验通；`dist/MolNova-portable.zip` 便携版已实测通过 | 在构建机安装 Inno Setup 6 (`winget install JRSoftware.InnoSetup`) |
| Windows 11 24H2 真机 GUI/Smoke | `BLOCKED_EXTERNAL` | Windows 10 22H2 (10.0.19045) 物理宿主机全流程已验通 | 物理 Windows 11 宿主机或干净 Windows 11 虚拟机 |
| Intel / AMD / WARP-only 真机矩阵 | `BLOCKED_EXTERNAL` | NVIDIA GeForce RTX 5060 Ti (591.86 Vulkan) 已全绿验通 | 配备 Intel Iris Xe/Arc 或 AMD Radeon 的目标测试机 |
| Authenticode 数字代码签名 | `EXTERNAL_CERT` | 便携包与文档明确声明“未签名”并提供 `SHA256SUMS.txt` | 组织级 EV/OV Windows 代码签名证书 |
