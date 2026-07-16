# 屏幕截图 + 变化检测（screen_capture / change_detector）契约

> 约束"截取活动窗口图像 + 判断内容是否真变化"的代码（`src-tauri/src/perception/screen_capture.rs` + `change_detector.rs`）。
> 内容来自阶段2b 实测（一次 spike + 单测踩坑），不是文档摘抄。
> 调研原文：`.trellis/tasks/07-15-phase2b-screen-capture/research/spike-screenshot.md`。

## 1. 截图：xcap 按 hwnd 枚举匹配（`screen_capture.rs`）

- `xcap::Window::all()` 枚举全部窗口 → 找 `w.id().ok().map(|id| id as isize) == Some(hwnd)` → `w.capture_image().ok()`。
- **`xcap::Window.id()` == Win32 HWND**（spike 实测确认）：2a 的 `foreground_hook` 拿到的 hwnd（`isize`）可以直接拿来匹配 xcap 窗口，不用维护第二套窗口标识。
- xcap 没有 `from_hwnd` API，只能枚举后过滤；窗口切换非高频（用户主动 Alt-Tab），枚举全部窗口的开销可忽略（spike 实测 17 个窗口瞬时完成）。
- 依赖：`xcap = "0.9.6"`（默认 feature 含 `image`）、`image = "0.25.10"`、`base64 = "0.22.1"`（PNG → base64）。三者均已在 rsproxy 镜像验证可解析。
- PNG 编码：`image::codecs::png::PngEncoder` 写入 `Vec<u8>` → `base64::engine::general_purpose::STANDARD.encode()`。编码失败（极罕见）返回空串，调用方按"本轮截图失败"同等处理，不 panic。
- 跨平台：xcap 本身跨平台（Win/Mac/Linux），代码不需要 `#[cfg(windows)]` 包裹；MVP 只在 Windows 验证端到端，非 Windows 下因为 hwnd 无来源（2a hook 只在 Windows 产生 hwnd 流）自然不会被调用。

## 2. 变化检测：自实现 aHash（`change_detector.rs`）

- 流程：`image::imageops::grayscale` → `resize_exact(8, 8, Lanczos3)` → 取 64 像素灰度均值 → 每像素 `> 均值` 置 1 → 64-bit `u64` hash。
- 判定：`content_changed(new, prev, threshold)` —— `prev == None`（首次）恒为"变化"；否则 Hamming distance（`(new ^ prev).count_ones()`）`> threshold` 才算变化。阈值初定 `5`（64bit 里约 7.8% 差异容忍度）。
- 不用 `img_hash` crate、不用 pHash：屏幕截图不存在旋转/缩放场景，aHash 的鲁棒性已经够用，自实现零额外依赖风险。

### ⚠️ 踩过的坑：单测别用纯色图，会退化成"全零/全一"看不出差异

**现象**：最初写单测用 `RgbaImage::from_fn(w, h, |_, _| Rgba([0,0,0,255]))`（纯黑）和纯白各生成一张图对比，断言"应该判定为变化"，结果**测试失败**——两张图算出来的 hash **完全相同**（都是 `0`）。

**根因**：aHash 的判定逻辑是"每个像素值 **是否大于** 8x8 缩放后的整体均值"。一张**纯色图**缩放后每个像素都精确等于均值本身，`p > mean` 对所有像素恒为 `false`——不管这个纯色是黑是白是灰，缩放后全都算出同一个全零 hash。这不是 bug，是 aHash 算法对"完全均匀单色"这个退化输入的数学必然结果（真实截图不会是纯单色，所以不影响生产代码正确性，只是暴露了测试数据设计的问题）。

**修法**：测试图案必须有**内部对比度**（比如棋盘格），保证缩放后一部分像素高于均值、一部分低于均值，才能真正测出 hash 的区分度：

```rust
/// 棋盘格图案：8x8 缩放后每格对应一个采样像素，保证均值恰好在两色中间。
fn checkerboard(light: u8, dark: u8, w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let cell = 8; // 64x64 图、8 格 → 每格 8px，缩放到 8x8 后每格恰好 1 像素
        let on = ((x / cell) + (y / cell)) % 2 == 0;
        let v = if on { light } else { dark };
        image::Rgba([v, v, v, 255])
    })
}
```

**推广规则**：任何基于"像素/数值与整体统计量（均值/中位数）比较"的哈希、去重、聚类类算法，写单测时都要确认测试数据在该统计量上**不是退化的常量输入**——纯色、全零、全同值这类"看起来最简单"的测试夹具，恰恰最容易让这类算法测不出真实的区分能力。

## 3. 可注入测试点（仿 2a 的 `WindowInfoFn` 模式）

```rust
pub type CaptureFn = Box<dyn Fn(isize) -> Option<image::RgbaImage> + Send + 'static>;
```

`run_perception` 新增 `capture_fetcher: Option<CaptureFn>` 参数，默认 `None` 用真实 `capture_window`；单测注入假 `RgbaImage`，避免测试依赖真实 Win32/xcap 环境。用"返回 `panic!` 的假 fetcher"可以反向验证"某分支下 capture 根本没被调用"（如黑名单/暂停分支），比加计数器更直接——若该分支误调用了 capture，测试直接 panic 失败，信号很清楚。

## 4. 隐私（reliability 2.5，同 win32-foreground-hook.md §5 的原则）

- 截图只在内存：`RgbaImage` 算完 aHash + 编码 base64 后离开作用域即释放；`last_hash` 只存 8 字节 `u64`，不留图像副本。不落盘（grep 确认无 `fs::write`/`File::create` 涉及图像）。
- 黑名单命中（复用 2a 的 `is_sensitive`）：**连截图都不做**（比 2a 只 redact title 更严——根本不产生画面），不是"截了再打码"。
- 暂停（复用 2a 的 `paused` AtomicBool）：截图前 `continue`，连 capture 调用都不发生。
- `tracing` 只打 `process_name`/`scene`/"screen captured"，绝不打 `image_base64`。
- 前端只收轻量 `ScreenCapturedPayload{process_name, scene, captured_at}`（camelCase），**不转发 image**——`image_base64` 只留在 Rust 内部 `EventBus`，服务未来的视觉理解模块（阶段3）。

## 5. 跨层类型 camelCase 约定（教训：写 design/implement 文档时容易漏检）

新增跨 IPC 的 Tauri 事件载荷（如本模块的 `ScreenCapturedPayload` / `screen-captured` 事件）**必须**加 `#[serde(rename_all = "camelCase")]`，对齐既有的 `PerceptionUpdatePayload` 范式（见 `type-safety.md`）。

**踩过的坑**：2b 的 `implement.md` 初稿曾把 `ScreenCapturedPayload` 写成裸 snake_case（无 `rename_all`），前端类型也对应写成 `process_name`/`captured_at`——这会导致同一个 `PerceptionIndicator.tsx` 组件里，`perception-update` 事件是 camelCase 字段，`screen-captured` 事件却是 snake_case 字段，两套风格混在一起。在实现前 review 阶段发现并改正。**规则**：起草涉及新 Tauri 事件/命令载荷的设计文档时，先看一眼同一个前端组件里已有的兄弟事件/载荷用什么大小写约定，不要凭感觉另起一套。

## 6. 相关代码

- `perception/screen_capture.rs` — `capture_window` + `encode_png_base64`
- `perception/change_detector.rs` — `ImageHash` + `hash` + `content_changed` + `AHASH_THRESHOLD`
- `perception/mod.rs` — `run_perception` 整合截图+aHash（`CaptureFn` 注入点）
- `commands.rs` — `run_screen_captured_bridge`（bus→前端，轻量无 image）
- `research/spike-screenshot.md`（本任务目录下）— xcap 选型 spike 原始记录
