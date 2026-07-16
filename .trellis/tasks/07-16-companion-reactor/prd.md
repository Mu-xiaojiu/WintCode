# Companion化：perception消费端从code_advisor改为吐槽反应器

## 背景

`code_advisor`（屏幕感知 → 给代码建议）从未落地——文档幽灵，代码不存在。
`brain-bridge-gateway` 和 `memory-subsystem-mvp` 已完成，companion 的"大脑"和"记忆"就绪，
现在需要接上感知消费端：用户切窗口/屏幕变化时，companion 偶尔自动冒出一句吐槽。

父任务 PRD 已拍板：perception 骨架原样保留（`window_tracker`/`screen_capture`/`change_detector`/
`trigger` 四件套不动），只新增一个 bus 订阅者——companion_reactor。

## Goal

构建一个常驻后台任务（companion_reactor），订阅 EventBus 的感知事件，
经"冷却 + 概率"双层闸门过滤后，调用 brain_bridge 生成一句简短的场景吐槽/评论，
emit `companion-reaction` 事件给前端展示。

核心体验：用户切到写代码的窗口 → companion 偶尔冒出"又在写 bug 啊"之类的随口吐槽。
不是每次都触发，不会刷屏。

## Requirements

### 功能要求

- **订阅感知事件**：监听 `Event::WindowFocused`（窗口切换）和 `Event::ScreenPerceived`
  （屏幕内容变化）两种事件。
- **冷却闸门**：两次反应之间有最小间隔（默认 60s），防止短时间密集触发。
- **概率闸门**：通过冷却后仍按概率抽样（默认 0.3），避免行为过于确定性。
- **同场景降权**：如果上次反应的场景和这次相同，用更低的概率（默认 0.1），
  避免"一直在 coding 场景 → 一直吐槽 coding"。
- **敏感窗口跳过**：`blocked == true` 的事件绝不触发反应（隐私边界）。
- **调用 brain_bridge**：通过共享的 `BrainBridge` 实例调用大脑网关，生成吐槽内容。
  brain_bridge 内部有 `prompt_lock` 串行化，reactor 与聊天请求自动排队，不会冲突。
- **反应 ephemeral**：反应内容不写入 `ConversationSession`（不污染对话历史），
  不持久化到 SQLite——它是临时弹幕，不是对话轮次。
- **人设 prompt**：内置默认 companion 人设（活泼、毒舌、简短），可未来配置化。
- **前端交付**：通过 Tauri 事件 `companion-reaction` 推送，前端展示后自动淡出。

### 非功能要求

- 反应失败（brain_bridge 错误、网关未配置）时静默跳过，不影响应用正常运行。
- reactor 与 perception bridge / screen-captured bridge 互不干扰（各自独立订阅 bus）。
- 不引入新的外部依赖（不新增 `rand` crate）。

### Non-Goals

- 不做反应内容的持久化/检索（反应是一次性的弹幕）。
- 不做人设配置 UI（内置默认人设，后续迭代加设置面板入口）。
- 不做反应与对话上下文的融合（反应是独立流，不引用对话历史）。
- 不做 Live2D 嘴型同步联动（Live2D 导入器是另一个子任务）。

## Acceptance Criteria

- [ ] `companion_reactor` 模块创建完成，订阅 `WindowFocused` + `ScreenPerceived`
- [ ] 冷却闸门：`should_react` 在冷却期内对任何事件返回 false（单元测试验证）
- [ ] 概率闸门：`should_react` 按 roll 值与概率阈值比较决定是否触发（单元测试验证）
- [ ] 同场景降权：相同 scene 使用更低的概率阈值（单元测试验证）
- [ ] 敏感窗口（blocked=true）不触发反应
- [ ] 反应通过 brain_bridge 生成，经 `companion-reaction` 事件推送到前端
- [ ] `cargo test --lib` 全部通过（新增测试 + 既有测试不回归）
- [ ] `cargo build` 零错误
- [ ] `npx tsc --noEmit` 零错误
- [ ] 前端能显示反应内容（UI 有展示区域）
