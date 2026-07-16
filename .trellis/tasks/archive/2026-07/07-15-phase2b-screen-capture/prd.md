# 阶段2b：屏幕捕获 + 变化检测

## Goal

实现 architecture.md 阶段2 的**截图 + 变化检测部分**（roadmap 步骤 8）：在 2a 检测到前台窗口切换后，截取当前活动窗口的图像，用感知哈希判断屏幕内容**是否真的变化**（仅窗口标题变了≠内容变了），内容确有变化时经事件总线广播 `ScreenPerceived`（带 image）。这是阶段2"让助手看得见"的收尾——2a 让它知道"在哪个窗口"，2b 让它拿到"窗口长什么样"。

补齐 reliability 2.5 的**截图隐私完整版**（2a 的 TODO 转入本期）：截图内存即焚、不落盘、不进日志、命中敏感黑名单的窗口不截图。

## Background

- **2a 已交付**（`.trellis/tasks/archive/2026-07/07-13-phase2-window-perception/`）：`window_tracker`（拿 hwnd/title/exe/scene）、`foreground_hook`（SetWinEventHook 事件驱动）、`trigger`（去抖）、`run_perception`（消费 hook 的 hwnd 流 → 去抖 → 黑名单过滤 → publish `WindowFocused`）、前端 `PerceptionIndicator`、`set_perception_paused` 暂停开关。
- `event_bus.rs` 里 `ScreenPerceivedData {}` 是**空占位**（带 `#[allow(dead_code)]` 前瞻注释），2b 要填 `image` 等字段。
- 2a 的黑名单机制（`perception/mod.rs::is_sensitive` + `SENSITIVE_KEYWORDS`）只屏蔽 title/exe 不发前端；2b 要把它**扩展到截图**：命中黑名单的窗口**根本不截图**。
- architecture 4.2「感知引擎」：`screen_capture`（捕获活动窗口/全屏，输出可供多模态模型使用的 buffer）、`change_detector`（感知哈希 pHash，内容未变则跳过推理，省 token/算力）。
- 本任务**不调用视觉模型**——只交付"截图 + 判断变化 + 发事件（带 image）"；把 image 转成结构化文字描述是阶段3（code_advisor 才消费，且视觉 API 供应商未定）。

## Requirements

### In scope（本任务交付）

1. **`perception/screen_capture.rs`**：截取当前活动窗口（由 hwnd 标识）的图像，输出内存中的图像数据（`RgbaImage` / base64，供后续视觉 API 用），**不落盘**。先支持 Windows。截活动窗口而非全屏（隐私更好——只截用户当前关注的应用，不混入桌面其他内容）；spike 确认 crate 可行性，若所选 crate 只能截显示器，design 决定 fallback（截主显示器）。
2. **`perception/change_detector.rs`**：对截图计算感知哈希（pHash 或 aHash/dHash），与上次对比；内容未变化 → 跳过推理。解决"窗口标题从 `main.rs` 变 `main.rs · 已修改` 但画面没变"这种假变化。
3. **事件总线**：填充 `ScreenPerceivedData`（至少 `image` + 关联的窗口上下文 process_name/scene/pid）。事件可丢（旧截图过时无所谓）——走 broadcast（与 2a 一致）。
4. **接入 `run_perception`**：窗口切换（2a 已检测）→ 截图 → pHash 变化检测 → 内容变了才 publish `ScreenPerceived`。复用 2a 的焦点切换作为截图触发，**不引入新触发器**（空闲/保存/剪贴板留给后续）。
5. **截图隐私完整版**（reliability 2.5）：
   - 截图**只在内存**：不落盘（不写临时文件/不写 DB）、`tracing` 绝不打图像数据或窗口 title/exe。
   - 命中敏感黑名单（复用 2a 的 `is_sensitive`）的窗口**不截图**（连截都不截，比 2a 只 redact title 更严）。
   - 暂停感知时不截图（复用 2a 的 `paused` 开关）。
   - 截图数据用完即丢（pHash 计算后，image 仅随事件流转，不留副本）。
6. **全平台编译**：`#[cfg(not(windows))]` 下截图返回空/None（保证非 Windows 也能编译，功能只在 Windows 生效，MVP 只验 Windows）。

### Out of scope（阶段3 或更后）

- **视觉理解**（截图 → 云端视觉 API → 结构化文字描述）——阶段3；供应商未定，2b 验收不依赖外部 API。
- **code_advisor / translator** 等消费截图**内容**的功能模块——阶段3。
- 新触发器（空闲后恢复 / 文件保存 / 剪贴板变化）——MVP 复用 2a 焦点切换。
- 多显示器精细处理（MVP 截前台窗口所在显示器/窗口）。
- 截图频率限制 / 节流（去抖 + pHash 已大幅减少重复推理；显式节流留后续）。

## Acceptance Criteria

- [ ] 截图：切到 VSCode 后，`ScreenPerceived` 事件的 image 是 VSCode 窗口的有效图像（spike 验证 crate 实测可截到活动窗口）。
- [ ] 变化检测：同一画面（仅标题文字微变）不重复 publish `ScreenPerceived`（pHash 命中"未变化"）；切到不同应用/内容确实变化时才发。有单测覆盖"变化→发 / 未变化→不发"。
- [ ] `ScreenPerceived` 走 broadcast（可丢语义），携带 image + 窗口上下文（process_name/scene）；复用阶段1/2a 的 droppable 测试范式。
- [ ] 隐私-不落盘：截图数据不写任何文件/DB（grep 确认无 write 路径）；`tracing` 不打图像/title/exe。
- [ ] 隐私-黑名单：切到密码管理器/银行等敏感窗口时**不截图**（不产生 `ScreenPerceived` 的 image，或只发屏蔽标记不发 image）。
- [ ] 暂停：`set_perception_paused(true)` 后不截图（连截图调用都不做）。
- [ ] 非 Windows 平台编译通过（截图路径返回空实现）。
- [ ] 关闭 app 不留残留（截图无后台线程/句柄泄漏；截图在现有 perception async 任务内同步完成，不额外起线程）。

## Constraints

- 复用 2a 的 `EventBus`、`run_perception`、`foreground_hook`、`is_sensitive` 黑名单、`paused` 开关——不另造。
- 截图 crate 尽量选跨平台的，但 MVP 只验证 Windows（与 2a 一致）。
- 截图触发复用 2a 焦点切换事件，不新增 trigger 源。
- 视觉理解（截图→文字）明确推迟到阶段3，不在本期。
- 遵循 `.trellis/spec/`（2a 后已填充：directory-structure/error-handling/logging/quality 等 backend + frontend spec；按 spec + architecture 文档）。

## Notes

- 复杂任务，需 `design.md` + `implement.md` 才能 `task.py start`。
- **前置 spike（待做）**：① 截图 crate 选型——候选 `xcap`（支持按窗口截）/`screenshots`（多按显示器）/直接 `windows` crate GDI BitBlt（能精确截 hwnd）；要在镜像源（rsproxy）能找到 + 实测能截活动窗口 + 输出格式可 base64。② pHash 方案——候选 `img_hash` crate / 自实现（`image` crate 缩放 + 灰度 + 均值哈希 aHash，对"内容是否变化"够用且无额外依赖风险）。
- 关键依据：architecture.md 4.2、architecture-reliability.md 2.5。
- 参考上期模式：2a 的 spike（`research/spike-active-window.md` + `spike-foreground-hook.md`）先验证最大未知，代码迁自 spike example。
