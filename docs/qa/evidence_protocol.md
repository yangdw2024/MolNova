# Evidence Protocol — 验收证据制度

## 原则

1. **真实命令，真实输出**：每个任务的 PASS 必须有真实运行的命令和输出日志
2. **退出码为 0**：只有 exit code 0 才能标记 PASS
3. **不可伪造**：禁止用 mock/stub/TODO 标记完成
4. **诚实阻断**：缺硬件/数据时标记 BLOCKED_*，不伪造通过

## 证据格式

每个任务必须包含：
- `test.log`：真实命令输出，包含 COMMAND 行和 EXIT_CODE: 0 行
- `review.md`：完成内容、关键决策、已知问题、验收结论

## 阻断分类

| 类别 | 含义 | 处理方式 |
|------|------|---------|
| BLOCKED_ENV | 环境缺失（无 Rust/无依赖） | 能做的先做，记录阻断 |
| BLOCKED_HARDWARE | 硬件缺失（无 GPU/无独显） | CPU 部分照做，GPU 部分标记 |
| BLOCKED_DATA | 数据缺失（无真实大文件） | 用合成 fixture，真实数据标记 |
| BLOCKED_TOOL | 工具缺失（无签名工具等） | 记录缺口，不伪造 |

## 性能测试口径

- **frame p50/p95**：1000 帧采样，中位数和 95 分位
- **memory Private Bytes**：任务管理器或 psapi 测量
- **cold-start**：从双击到第一帧渲染的时间

## 禁止事项

- 禁止把 estimated 写成 measured
- 禁止把 demo 截图当成完整功能
- 禁止把"应该可以"当成"已验证"
- 禁止跳过测试直接标记 PASS
