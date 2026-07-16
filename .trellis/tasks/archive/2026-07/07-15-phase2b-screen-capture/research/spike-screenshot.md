# Research: 屏幕截图 crate 选型（阶段2b spike）

- **Query**: 阶段2b 截图用什么 crate？能否截活动窗口 + 与 2a window_tracker 的 hwnd 对接？
- **Scope**: 本地实跑验证（Win10 + xcap v0.9.6 + image v0.25.10）
- **Date**: 2026-07-15
- **方式**: 现场写 spike example + cargo build/run

## 结论

- **`xcap v0.9.6` 实测可用**（rsproxy 镜像可解析）。能枚举所有窗口、对指定窗口 `capture_image()` 拿到非空 `image::RgbaImage`、截到真实画面。
- **`xcap Window.id()` = Win32 HWND**：spike 实测 `id=0x30b54` 完全匹配 `GetForegroundWindow()` 的 `0x30b54`。**2a 的 `foreground_hook` 拿到的 hwnd（isize）可直接匹配 xcap 窗口**（`w.id()? as isize == hwnd`），无缝对接——不用维护两套窗口标识。
- **xcap v0.9 没有 `is_active()`**——识别前台窗口靠 Win32 `GetForegroundWindow` 拿 hwnd 再按 id 匹配；而 2a 的 hook 流已经提供 hwnd，所以 2b 直接用那个 hwnd 匹配 xcap 窗口即可。
- `capture_image()` 返回 `image::RgbaImage`（image crate），可直接用于 aHash 缩放/灰度，也可编码成 PNG/JPEG base64 供未来视觉 API（阶段3）。
- 候选比较：`screenshots` 多按显示器（不易截指定窗口）；`windows-capture`/`win-screenshot` 是 Windows-only（与跨平台编译约束冲突，需 cfg 包裹）；直接 `windows` crate GDI BitBlt 能精确截 hwnd 但要写较多 unsafe。**xcap 跨平台 + id 对接 hwnd + 返回标准 RgbaImage，是最佳选择。**

## 验证（spike）

代码：`src-tauri/examples/spike_screenshot.rs`（throwaway，规划后由 `perception/screen_capture.rs` 取代）。
运行：`cargo run --example spike_screenshot --manifest-path src-tauri/Cargo.toml`

结果（本机当前前台 IntelliJ IDEA）：
```
Win32 foreground hwnd = 0x30b54 (199508)
xcap total windows: 17
[FG] id=0x30b54 app="IntelliJ IDEA" title="UAMS – application.yml ..."
  OK 1421x852 (4842768 bytes)
  fg pixel[0,0] rgba=[255, 255, 255, 255]
[  ] id=0x20a64 app="Windows Terminal Host" title="uams"
  OK 1228x688 (3379456 bytes)
xcap id matched Win32 fg hwnd: true
captured images: 3
```

## 关键实现点（给 design/implement 用）

- **依赖**：`xcap = "0.9"`（默认 feature 含 image）、`image = "0.25"`（RgbaImage 处理 + aHash 缩放/灰度）。两者 rsproxy 镜像均已验证可解析。
- **从 hwnd 截图**：`Window::all()?` → 找 `w.id()? as isize == hwnd` → `w.capture_image()?`。每次窗口切换枚举所有窗口匹配——窗口切换非高频（用户主动 Alt-Tab），枚举 17 个窗口耗时可忽略，可接受。
- **无 is_active**：前台 hwnd 由 2a 的 `foreground_hook` 流提供，2b 用它匹配 xcap 窗口；不引入 xcap 的前台概念。
- **RgbaImage 用途**：① aHash 变化检测（image `resize_exact` + `grayscale`）；② 未来编码 base64 给视觉 API（阶段3，本期不做）。
- **跨平台**：xcap 本身跨平台（Win/Mac/Linux）；本项目 MVP 只验 Windows，截图代码天然跨平台，非 Windows cfg 下返回 None（与 2a 的 `#[cfg(not(windows))]` 空实现一致）。
- **隐私**：`capture_image` 返回的 `RgbaImage` 只在内存；pHash 计算后随事件流转，用完即丢；**绝不落盘、绝不进 tracing**。

## aHash 方案（change_detector，未单独 spike——标准操作、风险低）

- 流程（全用 image crate，零额外依赖）：`RgbaImage` → `image::imageops::grayscale` → `resize_exact(8, 8, Lanczos3)` → 取 64 像素灰度均值 → 每像素 > 均值置 1 → 64-bit hash（u64）。
- 对比两次 hash 的 Hamming distance，阈值 ≤ N（design 定，初定 5）视为"内容未变化"，跳过 publish。
- 解决"窗口标题文字微变但画面没变"的假变化（2a 的 trigger 只看 process_name+title，会误判这种）。
- implement 时写单测（构造相似/不同的 RgbaImage 验证 aHash 判定），不独立 spike。
