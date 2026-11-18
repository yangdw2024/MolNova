# Agent 断点恢复（MolNova v4.2 Rebuild）

- **当前版本**：MolNova v4.2 rebuild
- **工作仓库**：`work/MolNova`
- **门禁工具**：`v5_blueprint/MolNova_完整核验_全产品无人值守重建包_20261029/50_QA_工具/gate_v2.py`
- **产品准备状态**：`NOT_READY`
- **已完成任务**：
  - `F0-01` (VERIFIED): commit `d4a2e0a3b048994db44ff8f3b693dfd46b59fa6f` — 恢复干净 Windows 工程、锁定 Rust 1.99.1、清理 clippy warning 掩盖
  - `F0-02` (VERIFIED): commit `aad765748dabd03c4b490f50c3083103fbcd02e1` — 冻结 `tests/golden/reference.json`、fixtures、FIPS 180-4 SHA-256 与 `mnbench verify`
- **当前推进**：`F0-03`（严格门禁与证据制度） -> `F0-04` -> `F1`（PDB/GRO 精确解析） -> `F2`（GPU/egui 真实渲染） -> `F3`+
- **恢复命令**：
  `python v5_blueprint/MolNova_完整核验_全产品无人值守重建包_20261029/50_QA_工具/gate_v2.py next`
