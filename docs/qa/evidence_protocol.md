# Evidence Protocol — 严格验收证据制度（v5 Rebuild）

## 核心原则

1. **历史账本零继承**：任何历史 `evidence/*/test.log` 中的 `PASS` 均作废，仅作只读审计参考。
2. **机器捕获真实命令**：所有验收命令必须通过 `gate_v2.py run`（`shell=False`）捕获，生成 `run-NNNN.json`、`run-NNNN.stdout`、`run-NNNN.stderr` 及其 SHA-256 校验值。禁止手写 `EXIT_CODE: 0`。
3. **禁止零测试空过**：`cargo test <selector>` 的 stdout/stderr 中必须真实出现匹配 `^test \S*<selector>\S* \.\.\. ok$` 的通过记录，且必须同时包含 `cargo test --workspace` 全量运行记录。
4. **Git Commit 绑定**：`review.json` 中的 `code_commit` 必须与工作仓库真实 `HEAD` 匹配，且至少包含 2 项指向非空证据文件的检查项。
5. **视觉证据强制要求**：`requires_visual_evidence = true` 的任务必须提供有效 `scene.png`（PNG 签名校验且分辨率 >= 640x360）。
6. **诚实阻断**：外部硬件/签名证书/外部数据不可获取时，使用 `gate_v2.py block` 标记 `BLOCKED_EXTERNAL` 并附真实缺失证据，绝不伪造通过。
