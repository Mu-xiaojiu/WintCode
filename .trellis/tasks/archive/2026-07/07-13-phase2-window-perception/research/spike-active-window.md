# Research: Windows 活动窗口检测（阶段2 spike）

- **Query**: 阶段2 活动窗口检测用什么 Rust crate？wrapper 还是自己调 Win32？
- **Scope**: 本地实跑验证（Win10 + windows crate v0.62.2）
- **Date**: 2026-07-13
- **方式**: 现场写 spike example + cargo build/run

## 结论

- **`active-winpos-rs` 等 wrapper 在本项目镜像源（rsproxy）上找不到**（`cargo add` 报 not found；rsproxy 是全量镜像，找不到基本说明名字不对/不存在）。不纠结 wrapper 名字。
- **改用官方 `windows` crate 直接调 Win32**——镜像肯定有、无第三方 wrapper 失维风险、能拿到架构要的完整三件套（标题 / pid / **exe 完整路径**，很多 wrapper 反而拿不到路径）。架构"active-win 或等价方案"允许。
- **实测全通**：GetForegroundWindow + GetWindowTextW + GetWindowThreadProcessId + OpenProcess + QueryFullProcessImageNameW 全部可用。

## 验证（spike）

代码：`src-tauri/examples/spike_active_window.rs`（throwaway，规划后由 `perception/window_tracker.rs` 取代）。
运行：`cargo run --example spike_active_window --manifest-path src-tauri/Cargo.toml`

结果（本机当前前台）：
```
title = "✳ 修改EzAccess审核通过短信内容"
pid   = 6984
exe   = "C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_...\WindowsTerminal.exe"
```

## 关键实现点（给 design/implement 用）

- **依赖**：`windows = "0.62"`，features = `Win32_UI_WindowsAndMessaging, Win32_Foundation, Win32_System_Threading`。
- **HWND 判空**：v0.62 里 `HWND(pub *mut c_void)`，用 `hwnd.0.is_null()`（不是 `== 0`，会编译错 E0308）。
- **拿标题**：先 `GetWindowTextLengthW(hwnd)` 定缓冲大小，再 `GetWindowTextW(hwnd, &mut buf)`，按返回的 written 截断 → `String::from_utf16_lossy`。
- **拿 pid**：`GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32))`。
- **拿 exe 路径**：`OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?.ok()` → `QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf), &mut size)` → `CloseHandle(h)`。best-effort（拿不到返回 None，不影响主流程）。
- **进程名**：从 exe 路径取文件 stem（如 `WindowsTerminal`），用于场景判别（"写代码"/"浏览"）。
- 所有 Win32 调用是 `unsafe`；封一个安全的 `get_active_window() -> Option<ActiveWindow>` 给上层用。
