# 阶段2：屏幕感知（活动窗口检测）

## Goal

实现 architecture.md 阶段2 的**窗口检测部分**（roadmap 步骤 7、9、10，跳过 8 截图）：让助手"知道用户当前在哪个窗口"——检测活动窗口的标题/进程/可执行路径，焦点切换时触发，经事件总线广播，前端显示感知状态指示器（如"你在 VSCode 写代码"）。

这是阶段2a。截图 + 变化检测（步骤 8）拆到 **阶段2b**（视觉管线需要时再做，届时一并补 reliability 2.5 的截图隐私机制）。

## Background

- 阶段1 已交付事件总线（`event_bus.rs`，broadcast 可丢 + ChatMessage 经 Channel 无损），本任务复用它广播感知事件。
- 当前 `Event` 枚举有前瞻占位的 `ScreenPerceived`（原计划带 image）。本任务不产图，需要决定：新增一个"窗口切换"事件变体，还是复用 ScreenPerceived（image 留空）——见 design。
- architecture 4.2「感知引擎」：window_tracker（标题/进程/路径，场景判别）、trigger（MVP 先做"窗口焦点切换"）。
- 本任务**不做截图**，故 reliability 2.5 里"截图内存即焚/不落盘"那条暂不涉及；但**窗口标题本身也可能敏感**（浏览器标签名、文档名、密码管理器），需最小隐私处理（见 Requirements）。

## Requirements

### In scope（本任务交付）

1. **`perception/window_tracker.rs`**：检测当前前台窗口的标题 + 进程名 + 可执行路径（先支持 Windows）。
2. **`perception/foreground_hook.rs` + `trigger.rs`**：焦点切换触发——用 Win32 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` **事件驱动**监听（OS 主动通知前台窗口切换，非轮询）；`trigger.rs` 做去抖（hook 可能重复触发同一窗口）。专用线程 + 消息循环 + channel 桥接到 tokio（design 4.1）。
3. **`perception/mod.rs`**：组合 tracker + hook，跑一个 async 任务消费 hook 的窗口切换事件，窗口变化时往事件总线发感知事件。
4. **事件总线**：感知事件接入 `EventBus`（新变体或复用 ScreenPerceived，design 决定）。事件可丢（旧的过时无所谓）——走 broadcast。
5. **前端感知指示器**：订阅感知事件，显示当前活动应用 + 简单场景提示（如进程名=Code → "写代码"；Chrome/msedge → "看文档/浏览"）。纯展示，不做交互。
6. **最小隐私**（reliability 2.5 精简版）：
   - 一个"暂停感知"开关（用户随时可关，状态可见）——MVP 可先做前端按钮 + 命令，暂停后停止轮询/不发事件。
   - 窗口信息**只在内存**，不落盘、不打日志（标题可能含敏感内容）。
   - 敏感窗口**黑名单**（密码管理器/银行等关键字命中时不显示标题）——若成本低则本期做，否则记 TODO 到 2b。design 时定。

### Out of scope（阶段2b 或更后）

- 屏幕截图（`screen_capture`）+ 感知哈希变化检测（`change_detector`）——2b。
- 截图相关的隐私机制（内存即焚/不落盘/黑名单暂停的完整版）随 2b 一起做。
- 视觉理解（截图→文字）、code_advisor 等消费屏幕**内容**的能力——阶段2b/3。
- 多显示器/多工作区的精细处理（MVP 只看前台窗口）。
- 非轮询的事件驱动方案（WinEventHook）——MVP 轮询够用，hook 留优化。

## Acceptance Criteria

- [ ] 窗口检测：切到 VSCode，前端指示器显示当前在 VSCode（进程名/标题正确）；切到浏览器显示对应应用。
- [ ] 焦点切换触发：窗口变化时事件总线收到感知事件；窗口不变时不重复发（去抖）。
- [ ] 感知事件走 broadcast（可丢语义），有单测覆盖"窗口变化→发事件 / 不变→不发"。
- [ ] 暂停开关：点暂停后停止感知（不发事件、指示器显示已暂停）；恢复后继续。
- [ ] 窗口标题不进日志、不落盘（grep 确认；只在内存 + 经事件给前端）。
- [ ] hook 事件驱动不阻塞（回调 try_send 即返、闲时零开销）；关闭 app 不留 hook 线程孤儿。
- [ ] Windows 上活动窗口检测 crate 实测可用（spike 验证：能稳定拿到前台窗口的标题/进程/路径）。

## Constraints

- 平台：Windows 10（开发机）；crate 尽量选跨平台的，但 MVP 只验证 Windows。
- 复用阶段1 的 `EventBus`，不另造。
- 遵循 `.trellis/spec/`（当前只有 pi-rpc-protocol.md 是真内容，其余占位；按 architecture 文档 + 通用最佳实践）。

## Notes

- 复杂任务，需 design.md + implement.md 才能 task.py start。
- **前置 spike（已完成）**：① 拿窗口数据——`windows` crate 调 Win32（GetForegroundWindow + GetWindowTextW + GetWindowThreadProcessId + QueryFullProcessImageNameW）实测拿到标题/pid/exe 路径（`research/spike-active-window.md`）；② hook 链路——`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 专用线程 + PeekMessage 循环实测回调稳定触发、卸载干净（`research/spike-foreground-hook.md`）。代码迁自两个 spike example。
- 关键依据：architecture.md 4.2、architecture-reliability.md 2.5。
