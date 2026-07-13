# 阶段1：事件总线与 Pi 桥接

## Goal

实现 `architecture.md` 阶段1 路线图的步骤 3、4（事件总线 + Pi 桥接），打通"Tauri 主进程 ↔ Pi sidecar"的端到端链路：UI 输入文字 → Pi（经 GLM custom-provider）流式回复 → 前端渲染。事件总线和 Pi 桥接是后续感知层（阶段2）、功能模块层（阶段3）的基础设施。

## Background

- 脚手架已就绪（commit 6319f43）：Tauri + React + TS，但 Rust 后端只有默认 `greet` 命令；`event_bus.rs` / `pi_bridge/` / 模块目录均未建。
- GLM 接入已 spike 验证（commit f1122d4，`spike/pi-glm/`）：`pi --mode rpc` 的 JSONL 协议、custom-provider extension 均跑通，阶段1 最大技术风险已排除。调研原文见归档任务 `archive/2026-07/07-07-arch-review-hw-advice/research/pi-glm-integration.md`。
- 本任务是架构评审收尾后的第一个实现任务。

## Requirements

### In scope（本任务交付）

1. **事件总线** `src-tauri/src/event_bus.rs`
   - 基于 `tokio::sync::broadcast`（可丢消息场景）+ `mpsc`（不可丢场景）双通道。
   - 事件枚举：`ChatMessage`（不可丢）+ 前瞻定义 `ScreenPerceived` / `SystemState` / `ModuleAction`（可丢；本期不产生但占位，避免后续改枚举牵动核心）。
   - 可靠性分级按 `architecture-reliability.md` 2.4：`ChatMessage` 走不可丢通道。

2. **Pi 桥接** `src-tauri/src/pi_bridge/`
   - `sidecar.rs`：启动 `pi --mode rpc`（加载 GLM provider extension），进程健康监控 + 异常退出自动重启（带退避，避免崩溃循环刷屏，见 reliability 2.1）。
   - `rpc_client.rs`：异步 stdin/stdout JSONL 客户端，严格按 `\n` 分帧（**不**用 readline，它会把 U+2028/U+2029 也当分隔符，见 spike 踩坑），支持流式 `message_update(text_delta)` / `agent_end`。
   - `protocol.rs`：用 `serde` 定义 Pi RPC 消息类型（`prompt` / `message_update` / `agent_end` / `response` 等）。

3. **Tauri 命令**：暴露对话命令（前端调用 → 经 pi_bridge → Pi 流式回复回前端）。

4. **最小前端对话界面**：输入框 + 发送 + 渲染 Pi 流式回复，证明链路通（不做 zustand / react-markdown 等打磨，那是后续）。

### Out of scope（后续任务）

- 屏幕感知层 `perception/`（阶段2）。
- `Module` trait + `code_advisor` / `translator`（阶段3）。
- Pi sidecar 打包进应用（Node runtime + pi 包一起分发，阶段4 步骤17）——**本期用 `npx` 起 pi，需用户本机有 Node**。
- `ts-rs` 自动类型生成——本期前后端类型手工同步。
- 本地大脑 / 视觉理解 / 语音 / 记忆（阶段5+）。
- Pi 无人值守的高权限操作确认（reliability 2.6）——本期是用户主动发消息，确认层等模块层接入时再加。

## Acceptance Criteria

- [ ] 事件总线：`ChatMessage` 经不可丢通道传递、`ScreenPerceived` 等走可丢通道，有单元测试覆盖分级逻辑。
- [ ] Pi 桥接：能 spawn `pi --mode rpc`（带 GLM extension），发送 `prompt`，收到流式回复，`agent_end` 正常结束。
- [ ] sidecar 异常退出后自动重启（带退避），不会无限死循环刷屏。
- [ ] **端到端**：Tauri 应用里输入文字，Pi（GLM）流式回复在前端逐字显示。
- [ ] `GLM_API_KEY` 不落盘、不打日志（走环境变量，至少不写死在代码/配置里）。
- [ ] JSONL 客户端按 `\n` 分帧（非 readline），有针对 U+2028/U+2029 的测试。

## Constraints

- 平台：Windows 10（开发机），但代码尽量保持跨平台写法。
- Pi 经 `npx` 启动（需本机 Node 可用）；GLM provider extension 复用 `spike/pi-glm/glm-provider.ts`。
- 当前 `.trellis/spec/` 仍是占位模板（bootstrap 任务未完成），按 Rust/React 通用最佳实践 + `architecture*.md` 约定编码。

## Notes

- 复杂任务，需补 `design.md` + `implement.md` 才能 `task.py start`。
- 关键技术依据：`architecture.md` 4.1/4.3、`architecture-reliability.md` 2.1/2.4、`research/pi-glm-integration.md`。
