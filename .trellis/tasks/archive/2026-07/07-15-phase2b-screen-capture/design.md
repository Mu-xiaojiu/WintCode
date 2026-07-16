# Design — 阶段2b：屏幕捕获 + 变化检测

> 配套 `prd.md`。本文档只讲技术设计（边界、契约、数据流、取舍），执行清单见 `implement.md`。
> 截图核心已由 spike 验证（见 `research/spike-screenshot.md`）：`xcap` 的 `Window.id()` == Win32 HWND，能截活动窗口、返回标准 `image::RgbaImage`。

## 一、模块地图

新增 + 改动（`src-tauri/src/` 下）：

```
perception/
├── mod.rs            # 改：run_perception 流程扩展——publish WindowFocused 后，对非 blocked 窗口截图→aHash→变化才 publish ScreenPerceived；可注入 capture_fn 便于单测
├── screen_capture.rs # 新：capture_window(hwnd) -> Option<RgbaImage>（xcap Window::all 按 id 匹配 hwnd → capture_image）
├── change_detector.rs# 新：aHash（image 缩放+灰度+均值阈值 → u64）+ Hamming distance 对比
├── window_tracker.rs # 不变（2a）
├── foreground_hook.rs# 不变（2a）
└── trigger.rs        # 不变（2a 窗口级去抖）
event_bus.rs          # 改：填充 ScreenPerceivedData（image_base64 + 窗口上下文），去掉占位空结构
commands.rs           # 改：新增 screen-captured bridge（订阅 ScreenPerceived → emit 轻量载荷给前端，无 image）+ AppState 无需新字段
lib.rs                # 基本不变（run_perception 多一个可注入参数，默认 None）
```

前端：`src/components/PerceptionIndicator.tsx`（改：listen `screen-captured` 显示"已捕获"标记）+ `src/types.ts` 补 `ScreenCaptured` 类型。**不发 image 到前端**（隐私 + 体积，本期不消费 image）。

## 二、数据模型

### `ScreenPerceivedData`（填充 2a 的空占位）

```rust
/// 屏幕内容感知事件（阶段2b 产生）。
///
/// **隐私（reliability 2.5）**：`image_base64` 是屏幕内容（可能含敏感信息），**只在内存**——
/// 不落盘、不进 tracing、不发前端（前端走 `commands.rs` 的轻量 `ScreenCapturedPayload`）。
/// bus 是内部可信通道，服务未来 Rust 模块（阶段3 视觉理解）。
///
/// `image_base64` 为标准 base64 编码的 PNG，可直接作为视觉 API 的 image 输入（阶段3）。
#[derive(Debug, Clone, Serialize)]
pub struct ScreenPerceivedData {
    pub image_base64: String,   // base64(PNG) —— 视觉 API 标准输入；本期验证截→编码→事件链路
    pub width: u32,
    pub height: u32,
    pub process_name: String,   // 关联窗口（冗余自 WindowFocused，方便订阅者不回查）
    pub scene: Scene,
    pub pid: u32,
}
```

### aHash（change_detector 内部）

```rust
/// 感知哈希（64-bit aHash）。不 Serialize——纯内部状态，用于变化检测。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHash(u64);

/// aHash 阈值：Hamming distance ≤ 此值视为"内容未变化"（64bit 中容忍 ~7.8% 差异）。
/// 调小→更敏感（更容易判定变化）；调大→更宽容。初定 5，可按实测调整。
pub const AHASH_THRESHOLD: u32 = 5;

pub fn hash(img: &RgbaImage) -> ImageHash;
/// 新 hash 与上次对比：上次为 None（首次）→ 变化；distance > 阈值 → 变化。
pub fn content_changed(new: ImageHash, prev: Option<ImageHash>, threshold: u32) -> bool;
```

### 截图可注入函数（run_perception 单测用，仿 2a 的 WindowInfoFn）

```rust
/// 可注入的「hwnd → 截图」获取器。默认（None）用 xcap `capture_window`；单测注入假 RgbaImage。
pub type CaptureFn = Box<dyn Fn(isize) -> Option<RgbaImage> + Send + 'static>;
```

## 三、数据流

```
foreground_hook（2a 专用 OS 线程）→ hwnd 流（不变）
run_perception（2a + 2b 扩展，async 任务）:
  消费 hwnd → window_info（2a）→ trigger::changed?（2a 去抖）→ paused?（2a）
    → is_sensitive?（2a 黑名单）:
        是 → publish WindowFocused{blocked, title redacted}（2a），【2b: 不截图】
        否 → publish WindowFocused{full}（2a）
             → capture_window(hwnd)（2b 新）:
                 None（窗口失效/最小化/xcap 失败）→ log debug，跳过 ScreenPerceived
                 Some(rgba):
                   → hash = change_detector::hash(&rgba)（2b）
                   → content_changed(hash, last_hash, AHASH_THRESHOLD)?
                       否 → 跳过 ScreenPerceived（内容未变，省 encoding/算力），不更新 last_hash
                       是 → image_base64 = encode_png_base64(&rgba)
                            publish ScreenPerceived{image_base64, w, h, process_name, scene, pid}
                            last_hash = Some(hash)
screen-captured bridge（2b 新，订阅 bus）:
  收 ScreenPerceived → emit("screen-captured", ScreenCapturedPayload{processName, scene, capturedAt})（camelCase，同 2a PerceptionUpdatePayload 范式）
  （无 image——UI 轻量 + 隐私）
前端 PerceptionIndicator:
  listen("screen-captured") → 显示"已捕获 @时间"标记（证明 2b 在工作）
```

**两道去重闸**：
1. `trigger::changed`（2a）：process_name+title 没变 → 连截图都不做（窗口级）。
2. `change_detector::content_changed`（2b）：窗口变了但画面没变（如标题 `a.rs`→`a.rs*`）→ 截了图但不发 ScreenPerceived（内容级）。

**为什么 WindowFocused 和 ScreenPerceived 都发**：语义分离（2a design 4.6 已定）——WindowFocused 是"焦点变了"（轻、必发），ScreenPerceived 是"屏幕内容变了且有图"（重、有图、可丢）。未来模块按需订阅。

## 四、关键设计决策

### 4.1 截图：xcap 按 hwnd 匹配（spike 验证）
`capture_window(hwnd)`：`xcap::Window::all()` → 找 `w.id()? as isize == hwnd` → `w.capture_image()?`。spike 实测 xcap `Window.id()` 等于 Win32 HWND，与 2a 的 hook hwnd 无缝对接。窗口切换非高频，枚举所有窗口匹配的开销可忽略（实测 17 窗口瞬时）。

### 4.2 变化检测：自实现 aHash（非 img_hash crate）
流程全用 `image` crate（已加依赖）：`grayscale` → `resize_exact(8,8,Lanczos3)` → 64 像素灰度均值 → 每像素 > 均值置 1 → u64。零额外依赖、可控、对"内容是否变化"足够（不需要 pHash 的抗缩放/抗旋转鲁棒性——屏幕截图不存在旋转）。阈值 5（Hamming distance），implement 时单测验证相似/不同判定。

### 4.3 image 格式：base64 PNG（一次到位，为阶段3）
`ScreenPerceivedData.image_base64` = base64(PNG)。理由：① 视觉 API 标准输入就是 base64 image，阶段3 直接用，不用回头改结构；② PNG 无损，代码截图清晰；③ 本期验证完整链路（截→编码→事件）。代价是编码 + base64 体积（一张 ~500KB-1MB），但窗口切换低频、broadcast 内存可接受。aHash 在编码**之前**用 RgbaImage 算（不重复解码）。

### 4.4 截图隐私完整版（reliability 2.5，补 2a TODO）
- **不落盘**：RgbaImage / image_base64 只在内存 + 随事件流转；不写文件/DB/临时路径。grep 确认无 File::write / fs::write 涉及图像（AC）。
- **不进日志**：tracing 只打"screen captured"（process_name 可打，**绝不打 image_base64 / title / exe**）。
- **黑名单不截图**：命中 `is_sensitive` 的窗口连截图都不做（比 2a 只 redact title 更严——根本不产生画面）。复用 2a 的 `is_sensitive` + `SENSITIVE_KEYWORDS`，不另造。
- **暂停不截图**：复用 2a 的 `paused` AtomicBool，暂停时 run_perception 在截图前 `continue`（连 capture 调用都不做，真正"停止感知"）。
- **用完即丢**：RgbaImage 在算完 aHash + 编码 base64 后离开作用域即释放；last 只存 8 字节 u64 hash，不留图像副本。

### 4.5 同步截图（不 spawn_blocking）
`capture_image` + aHash + PNG 编码是同步阻塞操作（合计几十 ms），直接在 run_perception 的 async 任务里调。窗口切换非高频（用户主动 Alt-Tab），阻塞可接受。若未来触发器变高频（空闲轮询等），再改 `spawn_blocking`——本期注释说明，不过度设计。

### 4.6 前端最小反馈（不展示 image）
新增轻量 Tauri 事件 `screen-captured`（只 process_name/scene/timestamp，无 image）→ PerceptionIndicator 显示"已捕获"标记。让用户直观看到 2b 在工作，又不暴露屏幕内容。image 本身只留在 bus（内部）+ `#[ignore]` live 测试验收。

### 4.7 跨平台编译
`capture_window` 用 xcap（本身跨平台）；window_tracker 的 hwnd 在非 Windows 拿不到（2a hook 返回空 receiver），故截图代码在非 Windows 自然不被调用。aHash/encode 纯 Rust 跨平台。无需 `#[cfg]` 包裹（xcap 在 Linux/macOS 编译通过，只是 MVP 不验证）。

## 五、依赖变更

- `xcap = "0.9"`（已 spike 验证 rsproxy 可用；默认 feature 含 image）。
- `image = "0.25"`（已加；RgbaImage + grayscale + resize + PNG 编码）。
- `base64 = "0.22"`（PNG→base64；rsproxy 必有，spike 前 `cargo add --dry-run` 确认）。
- 无新增前端依赖（`@tauri-apps/api/event` listen 已在）。

## 六、取舍与明确推迟项

| 决策 | 选择 | 理由 |
|---|---|---|
| 截图 crate | xcap（非 screenshots/windows-capture） | 跨平台 + id 对接 hwnd + 返回标准 RgbaImage；spike 验证通 |
| hwnd→窗口 | `Window::all()` 按 id 匹配（非 from_hwnd） | xcap 无 from_hwnd API；枚举匹配低频可接受 |
| 变化检测 | 自实现 aHash（非 img_hash） | 零额外依赖；屏幕截图无需 pHash 鲁棒性 |
| image 格式 | base64 PNG（一次到位） | 阶段3 视觉 API 直接用；验证完整链路 |
| 截图触发 | 复用 2a 焦点切换（非新触发器） | MVP 不做空闲/保存/剪贴板触发 |
| 截图阻塞 | 同步调（非 spawn_blocking） | 低频可接受；高频触发时再优化 |
| 前端 | 轻量标记（不展示 image） | 隐私 + 本期不消费 image |
| 视觉理解 | 不做 | 阶段3；供应商未定 |
| 黑名单截图 | 命中不截图（非截后打码） | 比截了再处理更安全；根本不产生画面 |

## 七、AC 对照

| AC | 实现 |
|---|---|
| 截到 VSCode 有效图像 | xcap capture_window + `#[ignore]` live 测试断言 image_base64 非空可解码 |
| 变化检测：未变不发/变化才发 | change_detector::content_changed + 单测（相似图 distance≤5→不发；不同图→发） |
| ScreenPerceived 走 broadcast 可丢 | 复用 EventBus broadcast（阶段1 droppable 范式）；ScreenPerceivedData 填充 |
| 不落盘 | grep 无图像 write 路径；tracing 不打 image/title/exe |
| 黑名单不截图 | is_sensitive → 不调 capture_window（只 publish WindowFocused{blocked}） |
| 暂停不截图 | paused → 截图前 continue（复用 2a） |
| 非 Windows 编译 | xcap/image/base64 全跨平台；hwnd 在非 Windows 无来源，截图不被调 |
| 无残留 | 截图在现有 perception async 任务内同步完成，不额外起线程/句柄 |
