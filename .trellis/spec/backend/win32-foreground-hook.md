# Win32 活动窗口检测 + 前台 hook 接入契约

> 约束"检测 Windows 前台窗口 + 监听切换"的代码（当前：`src-tauri/src/perception/`）。
> 内容来自阶段2 实测（两个 spike + 一次 live 调试），不是文档摘抄——违反会导致编译错、回调不触发、或线程孤儿。
> 调研原文：`.trellis/tasks/archive/2026-07/07-13-phase2-window-perception/research/spike-active-window.md` + `spike-foreground-hook.md`。

## 1. 用官方 `windows` crate（非 wrapper）

- 活动窗口检测的 wrapper crate（active-winpos-rs 等）在 crates.io 上找不到/不稳定，且很多**拿不到 exe 完整路径**。直接用官方 `windows` crate 调 Win32——稳定、拿全数据（标题/pid/exe 路径）。
- **依赖 features**：`windows = "0.62"`，需要 `Win32_UI_WindowsAndMessaging`、`Win32_Foundation`、`Win32_System_Threading`、`Win32_UI_Accessibility`（hook 在 Accessibility 模块）。

## 2. 拿窗口数据（`window_tracker.rs`）

- **HWND 判空**：v0.62 里 `HWND(pub *mut c_void)`，用 `hwnd.0.is_null()`——**不是 `== 0`**（会 E0308）。
- 标题：`GetWindowTextLengthW(hwnd)` 定长 → `GetWindowTextW(hwnd, &mut [u16])` → 按返回 written 截断 → `String::from_utf16_lossy`。
- pid：`GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32))`。
- exe 路径：`OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?.ok()` → `QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf), &mut size)` → `CloseHandle(h)`。best-effort（拿不到返 None）。
- **process_name**：从 exe_path 取 `Path::file_stem()`（如 `Code`），供场景判别。
- 全是 `unsafe`；封一个安全的 `get_active_window() / get_window_info(hwnd) -> Option<ActiveWindow>` 给上层。非 Windows `#[cfg]` 返回 None（跨平台编译）。

## 3. 前台 hook（`foreground_hook.rs`，事件驱动非轮询）

- `SetWinEventHook(EVENT_SYSTEM_FOREGROUND=0x3, WINEVENT_OUTOFCONTEXT=0x0, Default::default(), cb, 0, 0, WINEVENT_OUTOFCONTEXT)`。
  - **常量用字面量**：v0.62 未导出 `EVENT_SYSTEM_FOREGROUND`/`WINEVENT_OUTOFCONTEXT` 符号，直接写 `0x0003u32`/`0x0000u32`。
  - **`PeekMessageW`**（无统一 `PeekMessage`；A/W 选 W）。OUTOFCONTEXT 事件经安装线程消息队列投递，**PeekMessage 抽队列时即触发回调**（无需 GetMessage 阻塞、无需 DispatchMessage）。
- **线程模型**：`std::thread::spawn` 专用线程装 hook + `while !shutdown { while PeekMessageW(...) {} sleep(20ms) }` + `UnhookWinEvent`。专用线程是必须的（OUTOFCONTEXT 事件要安装线程跑消息循环）。
- **回调无捕获**：`WINEVENTPROC` 是 `extern "system" fn`，不能闭包捕获。用 **thread_local** 在 hook 线程上存 `mpsc::Sender`，回调经 thread_local 拿到 sender。回调里只 `try_send`（满了丢，可丢语义），不做重活。
- **HWND 非 Send**：`HWND` 是裸指针，不能直接进 mpsc。转成 `isize` 跨 channel（消费端 `HWND(raw as *mut c_void)` 转回）。
- **shutdown**：`Arc<AtomicBool>` → 线程循环退出 → `UnhookWinEvent` → join。`ForegroundHookHandle` 持 stop+join；因 `shutdown(&mut self)` 会 take，**用 `Arc<Mutex<Option<ForegroundHookHandle>>>` slot** 在 setup 写入 / `RunEvent::Exit` take-shutdown。
- 回调只处理 `id_object == 0`（OBJID_WINDOW）且 hwnd 非空。

## 4. 跨层/状态同步：UI 本地状态别从事件流回灌

**踩过的坑**：感知更新载荷（`perception-update`）里带 `paused` 字段 + 前端 listener `setPaused(p.paused)`，会和暂停按钮的乐观翻转**竞态**——

- 点暂停按钮 → 应用**获焦** → hook 触发 perception-update{paused: 旧 false}（invoke 还没跑完）→ 覆盖前端刚 `setPaused(true)` → 显示"没暂停"，要点第二次。

**规则**：**前端按钮是唯一 toggler 的状态（如 paused），只在本地维护，不从事件流回灌**。Rust 侧的 `AppState.paused` 仍由命令维护给任务读，但**不进 perception 载荷**。二者经 按钮→invoke→AtomicBool 保持一致，无需回灌。同理适用于任何"用户操作的本地 UI 状态"。

> **若这个"要点两次"的现象以后再被报告一次**（2b 验收阶段真实发生过）：第一步永远是**先 grep 确认 `paused` 有没有被后续改动不小心重新塞回某个事件载荷**（比如新加了个事件、载荷里手滑带上了 `paused` 字段），而不是默认往"平台层面点击丢失"（WebView2/Chromium 吞点击之类）这个方向去猜——2026-07-15 曾有一次因为没先做这一步排查，走了不少弯路才发现是复述了这条已经修过的历史 bug。当前代码（`commands.rs::run_perception_bridge`、`PerceptionIndicator.tsx` 第 38-39 行注释）依然遵循本规则，若要怀疑该规则被破坏，先读这两处代码而不是先怀疑 OS/浏览器内核行为。

## 5. 隐私（reliability 2.5）

- `tracing` **绝不打 title / exe_path**，只打 process_name / scene。grep 验证。
- 窗口信息只在内存、不落盘。
- **黑名单**（密码管理器/银行支付/隐私浏览关键字，含中文）命中时：publish 的 `WindowFocused{blocked:true, title:"", exe_path:None}`（redacted），process_name/scene 保留。
- **跨 IPC 最小暴露**：bridge 给前端的 `PerceptionUpdatePayload` 只带 `{process_name, scene, blocked}`，**绝不带 title / exe_path**（即便 bus 上有）。

## 6. 相关代码

- `perception/window_tracker.rs` — 拿窗口数据 + `classify_scene` 场景判别
- `perception/foreground_hook.rs` — hook 线程 + 回调 + shutdown
- `perception/trigger.rs` — `changed()` 去抖
- `perception/mod.rs` — `run_perception`（消费 hook 流 → 去抖 → 隐私过滤 → publish）
- `commands.rs` — `run_perception_bridge`（bus→前端）+ `set_perception_paused`
