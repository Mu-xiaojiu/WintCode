# Implement — 阶段2：屏幕感知（活动窗口检测）

> 配套 `prd.md` + `design.md`。有序执行清单；每阶段跑验证，过门再进下一阶段。
> 两个核心未知都已 spike 验证：拿窗口数据（`research/spike-active-window.md`）+ hook 链路（`research/spike-foreground-hook.md`）。代码迁自两个 spike example。

## 阶段 A：事件总线加 WindowFocused
- [ ] A1. `event_bus.rs`：`EventType` 加 `WindowFocused`；`Event` 加 `WindowFocused(WindowFocusedData)`；`event_type()` 补分支
- [ ] A2. `WindowFocusedData { process_name, title, exe_path: Option<String>, pid: u32, scene: Scene }`
- [ ] A3. 单测：publish/subscribe WindowFocused 收发；event_type() 映射
**验证**：`cargo test event_bus`
**门 G1**：事件总线扩展编译过、测试绿。

## 阶段 B：window_tracker（迁 spike，拿窗口数据）
- [ ] B1. 建 `perception/mod.rs`（mod 声明 + 门面占位）、`perception/window_tracker.rs`
- [ ] B2. `ActiveWindow`、`Scene` 枚举、`classify_scene(process_name)`（内置小表）
- [ ] B3. `get_active_window() -> Option<ActiveWindow>` + `get_window_info(hwnd) -> Option<ActiveWindow>`：迁 spike 的 Win32 调用成安全封装（`#[cfg(windows)]` 真实现 / 非 Windows 返回 None）；从 exe_path 取 process_name（stem）
- [ ] B4. 单测 `classify_scene`：code→Coding、chrome→Browsing、未知→Unknown 等
- [ ] B5. `#[ignore]` live 测试：`get_active_window()` 返回 Some
- [ ] B6. 删除 `examples/spike_active_window.rs`（逻辑已迁入）
**验证**：`cargo test perception`（classify_scene 单测）
**门 G2**：window_tracker 编译过、classify_scene 单测绿；live 测试手动跑通。
**回滚点**：window_tracker 独立可提交。

## 阶段 C：foreground_hook（事件驱动监听，迁 spike）
- [ ] C1. 建 `perception/foreground_hook.rs`：`ForegroundHook::start() -> (Receiver<HWND>, ForegroundHookHandle)`——内部 `std::thread::spawn` 专用线程装 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)` + `PeekMessage` 循环
- [ ] C2. 回调（`WINEVENTPROC`）只 `try_send(hwnd)` 到 `tokio::sync::mpsc`（满了丢）；过滤 `id_object==0`、hwnd 非空
- [ ] C3. `ForegroundHookHandle::shutdown()`：`Arc<AtomicBool>` 置位 → 线程循环退出 → `UnhookWinEvent` → join
- [ ] C4. 常量用字面量（`EVENT_SYSTEM_FOREGROUND=0x3`、`WINEVENT_OUTOFCONTEXT=0x0`）；`PeekMessageW`；feature `Win32_UI_Accessibility`
- [ ] C5. `#[cfg(not(windows))]` 下 `start()` 返回永远 None 的空 receiver（跨平台编译）
- [ ] C6. `#[ignore]` live 测试：装 hook，sleep 几秒，断言 receiver 收到至少一个 hwnd（手动切窗口；或仅 smoke：装上能跑+干净卸载不崩）
**验证**：`cargo build` + 手动跑 live 测试
**门 G3**：foreground_hook 编译过；live smoke 跑通（装/触发/卸载）。
**回滚点**：foreground_hook 独立可提交。

## 阶段 D：trigger + perception 任务（消费 hook 事件）
- [ ] D1. `perception/trigger.rs`：`changed(a: &ActiveWindow, b: Option<&ActiveWindow>) -> bool`（process_name + title 不同即变）；单测
- [ ] D2. `perception/mod.rs`：`spawn_perception(bus, hook_rx, paused) -> JoinHandle`——启动 `get_active_window()` 播种；消费 hook_rx 的 hwnd → `get_window_info(hwnd)` → `changed`？→ `paused`？→ 黑名单？→ publish `WindowFocused`
- [ ] D3. 敏感黑名单：内置关键字集（keepass/1password/lastpass、银行/alipay、incognito/private）；命中发屏蔽标记、不 publish 全量
- [ ] D4. `tracing` 只打 process_name（**绝不打 title/exe_path**）
- [ ] D5. 单测：用可注入的 hwnd 流 + 假 window_info 验证：播种初始 / 不变不发 / paused 不发 / 黑名单屏蔽 / 正常 publish（把 window_info 获取做成可注入闭包，便于测）
**验证**：`cargo test perception`
**门 G4**：perception 任务单测绿（播种/去抖/pause/黑名单）。
**回滚点**：perception 模块独立可提交。

## 阶段 E：命令 + bridge
- [ ] E1. `commands.rs`：`PerceptionUpdatePayload { process_name, scene, paused, blocked }`（UI 安全，无 title/exe）
- [ ] E2. `set_perception_paused(paused: bool)` 命令：翻转 `Arc<AtomicBool>`
- [ ] E3. perception bridge：订阅 bus → 收 `WindowFocused` → `app.emit("perception-update", payload)`
- [ ] E4. AppState 加 `paused: Arc<AtomicBool>`
**验证**：`cargo build`
**门 G5**：编译过。

## 阶段 F：装配
- [ ] F1. `lib.rs`：建 `paused`；`AppState{bus, pi_bridge, paused}`；`.manage()`；`invoke_handler![..., set_perception_paused]`；setup 里起 `ForegroundHook` → `spawn_perception(bus, hook_rx, paused)` + spawn bridge（持 AppHandle）；`RunEvent::Exit` 钩子里 `hook_handle.shutdown()` + 已有的 pi shutdown
**验证**：`cargo clippy --all-targets -- -D warnings`
**门 G6**：clippy 无 warning。

## 阶段 G：前端指示器
- [ ] G1. `src/types.ts`：`PerceptionUpdate` + `Scene` 类型（snake_case 对齐）
- [ ] G2. `src/components/PerceptionIndicator.tsx`：`listen("perception-update")` → 显示场景 + 进程；暂停按钮（invoke `set_perception_paused`）；paused/blocked 状态
- [ ] G3. `src/App.tsx`：顶部接入指示器
- [ ] G4. 场景文案：Coding→"写代码"、Browsing→"浏览"、Terminal→"终端" 等
**验证**：`pnpm build`

## 阶段 H：端到端验收（AC）
- [ ] H1. `pnpm tauri dev`，Alt-Tab 切窗口（VSCode/浏览器/终端），指示器跟随变化
- [ ] H2. 不变窗口不刷屏（hook + 去抖）
- [ ] H3. 点暂停 → 显示已暂停、停止跟随；恢复后继续
- [ ] H4. grep 确认 title/exe 不进任何日志
- [ ] H5. 关闭 app 不留 hook 线程孤儿
- [ ] H6. 逐条核对 prd.md AC

**验证命令**：
```bash
cd src-tauri && cargo test                       # 含 #[ignore] 之外全过
cd src-tauri && cargo test -- --ignored          # live（get_active_window + hook smoke）
cd src-tauri && cargo clippy --all-targets -- -D warnings
pnpm build
pnpm tauri dev                                    # 端到端（人工，Alt-Tab）
```

## 验收对照
见 design.md 第七节。

## 回滚点
A（事件总线）、B（window_tracker）、C（foreground_hook）、D（trigger/perception）都是独立单元，可分别提交。

## Sub-agent 调度备注
- 实现 dispatch `trellis-implement`（带 prd/design/implement + jsonl manifest）。
- 验证 dispatch `trellis-check`。
- live hook/get_active_window 测试 + `pnpm tauri dev` 端到端需主会话/用户跑（手动切窗口）。
