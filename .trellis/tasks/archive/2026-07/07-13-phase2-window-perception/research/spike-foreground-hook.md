# Research: SetWinEventHook 前台窗口监听（阶段2 spike）

- **Query**: 用 `SetWinEventHook` 事件驱动监听前台窗口切换，在 windows crate v0.62 上 API 形状/线程模型是否成立？
- **Scope**: 本地实跑验证（Win10 + windows crate v0.62.2）
- **Date**: 2026-07-13

## 结论

- **完全可用**。专用线程装 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)` + `PeekMessage` 循环，前台切换时回调稳定触发、卸载干净。
- **`PeekMessage` 会派发 win 事件**：OUTOFCONTEXT 的事件经安装线程的消息队列投递，`PeekMessage` 抽队列时即触发回调（不需要 DispatchMessage）。所以可以用 `PeekMessage + sleep + 检查 shutdown 标志` 的循环（便于干净退出），而不必用阻塞的 `GetMessage`。

## 验证（spike）

代码：`src-tauri/examples/spike_foreground_hook.rs`（throwaway，规划后由 `perception/foreground_hook.rs` 取代）。
运行（15s 内手动 Alt-Tab）：
```
[hook] 已安装 —— ...
[hook] 前台窗口切换 → hwnd=0x303e0
[hook] 前台窗口切换 → hwnd=0xa0b1a
[hook] 前台窗口切换 → hwnd=0x303e0
[hook] 已卸载，线程退出
```
切走又切回，每次都触发；卸载无崩溃。

## 关键实现点（给 design/implement 用）

- **依赖 feature**：windows crate 需加 `Win32_UI_Accessibility`（`SetWinEventHook`/`UnhookWinEvent`/`HWINEVENTHOOK`/`WINEVENTPROC` 在这里）。完整 features：`Win32_UI_WindowsAndMessaging, Win32_Foundation, Win32_System_Threading, Win32_UI_Accessibility`。
- **常量未导出符号**：v0.62 没导出 `EVENT_SYSTEM_FOREGROUND` / `WINEVENT_OUTOFCONTEXT`，直接用稳定值：`EVENT_SYSTEM_FOREGROUND = 0x0003u32`、`WINEVENT_OUTOFCONTEXT = 0x0000u32`。
- **`PeekMessage` → 用 `PeekMessageW`**：v0.62 只导出 `PeekMessageA`/`PeekMessageW`（无统一 `PeekMessage`），用 `PeekMessageW`。返回 `BOOL`，`.as_bool()` 判。
- **回调签名**（`WINEVENTPROC`）：`unsafe extern "system" fn(HWINEVENTHOOK, u32 event, HWND, i32 id_object, i32 id_child, u32 thread, u32 time)`。只处理 `id_object == 0`（OBJID_WINDOW）且 hwnd 非空。
- **线程模型**：`std::thread::spawn` 一条专用线程 → 装 hook → `while !shutdown { while PeekMessage(...) {} sleep(20ms) }` → `UnhookWinEvent`。shutdown 用 `Arc<AtomicBool>`。
- **回调要快**：回调里只 `try_send(hwnd)` 到 `tokio::sync::mpsc`（满了丢，可丢语义）；重活在 async 任务做。
- **桥接到 async**：`tokio::sync::mpsc`，回调用 `try_send`（非阻塞），async 端 `recv`。
- **HMODULE 参数**：`SetWinEventHook` 的 `hmodwineventproc` 传 `Default::default()`（OUTOFCONTEXT 时忽略/需为 NULL）。
