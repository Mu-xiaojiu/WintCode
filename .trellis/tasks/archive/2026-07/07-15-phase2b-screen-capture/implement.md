# Implement — 阶段2b：屏幕捕获 + 变化检测

> 配套 `prd.md` + `design.md`。有序执行清单；每阶段跑验证，过门再进下一阶段。
> 截图核心已 spike 验证（`research/spike-screenshot.md`）：xcap id==hwnd、能截活动窗口。代码迁自 spike example。

## 阶段 A：依赖 + 事件总线填 ScreenPerceivedData
- [ ] A1. `cargo add base64`（先 `cargo add base64 --dry-run` 确认 rsproxy 可用；PNG→base64）。xcap/image 已在 Cargo.toml（spike 加的）。
- [ ] A2. `event_bus.rs`：填充 `ScreenPerceivedData { image_base64: String, width: u32, height: u32, process_name: String, scene: Scene, pid: u32 }`（替换空占位 `{}`）；去掉对应 `#[allow(dead_code)]`（字段会被 2b 构造）；保留 `EventType::ScreenPerceived` 已有映射。**同步修复**现有 `droppable_events_are_lost_for_lagging_subscriber` 测试里的 `Event::ScreenPerceived(ScreenPerceivedData {})` 空字面量（字段填充后编译不过，改成填好假值的构造）。
- [ ] A3. 单测：publish/subscribe `ScreenPerceived` 收发（带假 image_base64）；event_type() 映射；复用阶段1 droppable 范式验证 ScreenPerceived 可丢。
**验证**：`cd src-tauri && cargo test event_bus`
**门 G1**：事件总线扩展编译过、测试绿。

## 阶段 B：change_detector（aHash，纯函数易测）
- [ ] B1. 建 `perception/change_detector.rs`：`ImageHash(u64)` + `AHASH_THRESHOLD: u32 = 5` + `hash(img: &RgbaImage) -> ImageHash` + `content_changed(new, prev: Option<ImageHash>, threshold) -> bool`。
- [ ] B2. `hash`：`image::imageops::grayscale` → `resize_exact(8, 8, Lanczos3)` → 取 64 像素灰度均值 → 每像素 > 均值置 1 → u64。
- [ ] B3. `content_changed`：prev=None → true（首次）；否则 Hamming distance > threshold → true。
- [ ] B4. 单测：① 同色图 hash==hash（distance 0 → 未变）；② 全黑 vs 全白（distance≈64 → 变）；③ 两张略微不同的图 distance 落在阈值两侧的边界；④ `content_changed(first, None, _) == true`。
- [ ] B5. `perception/mod.rs` 加 `pub mod change_detector;` + re-export `ImageHash`/`hash`/`content_changed`/`AHASH_THRESHOLD`。
**验证**：`cd src-tauri && cargo test change_detector`
**门 G2**：change_detector 编译过、单测绿（相似→未变、不同→变）。
**回滚点**：change_detector 独立可提交（纯函数无副作用）。

## 阶段 C：screen_capture（xcap 截图，迁 spike）
- [ ] C1. 建 `perception/screen_capture.rs`：`capture_window(hwnd: isize) -> Option<RgbaImage>`——`xcap::Window::all()` 找 `w.id().ok()? as isize == hwnd` → `w.capture_image().ok()`。
- [ ] C2. `encode_png_base64(img: &RgbaImage) -> String`：`image::codecs::PngEncoder` 编码到 Vec<u8> → `base64::engine::general_purpose::STANDARD.encode()`。
- [ ] C3. `perception/mod.rs` 加 `pub mod screen_capture;` + re-export `capture_window`/`encode_png_base64`；定义 `pub type CaptureFn = Box<dyn Fn(isize) -> Option<RgbaImage> + Send + 'static>`。
- [ ] C4. `#[ignore]` live 测试：`capture_window(GetForegroundWindow())` 返回 Some（非空 RgbaImage）；`encode_png_base64` 返回非空 String 且 base64 解码回的 bytes 是合法 PNG 头。
- [ ] C5. 删除 `examples/spike_screenshot.rs`（逻辑迁入 screen_capture.rs）。
**验证**：`cd src-tauri && cargo build` + 手动跑 live 测试
**门 G3**：screen_capture 编译过；live 测试截到非空图 + 编码出合法 base64 PNG。
**回滚点**：screen_capture 独立可提交。

## 阶段 D：run_perception 整合截图 + aHash（核心）
- [ ] D1. `perception/mod.rs::run_perception` 加参数 `capture_fetcher: Option<CaptureFn>` + 内部 `last_hash: Option<ImageHash>` 状态。
- [ ] D2. 流程扩展（在现有 publish_window 之后，仅非 blocked 分支）：`capture_fetcher(hwnd)` → None 跳过（log debug）；Some(rgba) → `hash(&rgba)` → `content_changed`? 否→跳过；是→`encode_png_base64` + publish `ScreenPerceived{image_base64,width,height,process_name,scene,pid}` + `last_hash=Some(hash)`。
- [ ] D3. **黑名单不截图**：`is_sensitive` 分支只 publish `WindowFocused{blocked}`，**不调** capture_fetcher（截图根本不发生）。
- [ ] D4. **暂停不截图**：`paused` 分支 `continue` 在截图之前（2a 已有，确认截图步骤也在 paused 检查之后）。
- [ ] D5. tracing 只打"screen captured"（process_name 可打），**绝不打 image_base64/title/exe**。
- [ ] D6. 单测（注入假 capture_fetcher + 收集 ScreenPerceived + WindowFocused）：
  - 窗口变化 + 假截图 Some + aHash 变 → 发 ScreenPerceived（image_base64 非空）
  - 连续两次同截图（aHash 不变）→ 第二次不发 ScreenPerceived（WindowFocused 仍发——焦点变了）
  - capture 返回 None → 不发 ScreenPerceived、不崩
  - 黑名单窗口 → 不截图（capture_fetcher 不被调）+ 不发 ScreenPerceived
  - paused → 不截图
- [ ] D7. 更新现有 run_perception 测试 helper（`run_case`）以收集 ScreenPerceived + 传 capture_fetcher；2a 已有测试仍绿。
**验证**：`cd src-tauri && cargo test perception`
**门 G4**：run_perception 单测全绿（2a 用例回归 + 2b 新增变化检测/黑名单不截/失败跳过）。
**回滚点**：perception 模块整合后可提交。

## 阶段 E：commands bridge（screen-captured，轻量无 image）
- [ ] E1. `commands.rs`：`ScreenCapturedPayload { process_name, scene, captured_at: i64 }`，**加 `#[serde(rename_all = "camelCase")]`**（对齐 2a 的 `PerceptionUpdatePayload` 范式，JSON 输出 `processName`/`capturedAt`；无 image；timestamp 用 SystemTime→UnixEpoch 秒）。
- [ ] E2. `run_screen_captured_bridge(app, bus)`：订阅 bus → 收 `ScreenPerceived` → emit("screen-captured", payload)（**不转 image**）。
- [ ] E3. 复用 2a 的 `run_perception_bridge` 模式（两个 bridge 各订阅 bus，互不干扰）。
**验证**：`cd src-tauri && cargo build`
**门 G5**：编译过。

## 阶段 F：前端标记
- [ ] F1. `src/types.ts`：`ScreenCaptured` 类型（`processName`/`scene`/`capturedAt`，**camelCase 对齐**——同 `PerceptionUpdate`，对齐 `type-safety.md` 的 Rust↔TS 规则表，避免 `PerceptionIndicator.tsx` 里两个事件两套大小写）。
- [ ] F2. `src/components/PerceptionIndicator.tsx`：`listen("screen-captured")` → 显示"已捕获 @时间"标记（最近一次）；不涉及 image。
- [ ] F3. 场景文案复用 2a（Coding→写代码 等）。
**验证**：`pnpm build`

## 阶段 G：装配
- [ ] G1. `lib.rs`：`run_perception(bus, hook_rx, paused, None, seed, None)`——新增 capture_fetcher 参数传 None（默认 xcap）；spawn `run_screen_captured_bridge(app, bus)`（与现有 perception bridge 并列）。
- [ ] G2. 确认 `RunEvent::Exit` 不需新增清理（截图同步在 perception 任务内，无独立线程/句柄；任务随 hook_rx 关闭而退出）。
**验证**：`cd src-tauri && cargo clippy --all-targets -- -D warnings`
**门 G6**：clippy 无 warning。

## 阶段 H：端到端验收（AC）
- [ ] H1. `pnpm tauri dev`，Alt-Tab 切到 VSCode/浏览器/终端：指示器显示场景 + "已捕获"标记随切换刷新。
- [ ] H2. 内容去重：同一应用内仅标题微变（如编辑文件加 `*`）→ 不刷新"已捕获"（aHash 判定未变）；切不同应用 → 刷新。
- [ ] H3. 黑名单：切到密码管理器/银行窗口 → 不捕获（"已捕获"不刷新，前端显示 blocked）。
- [ ] H4. 暂停：点暂停 → 不捕获；恢复 → 继续。
- [ ] H5. grep 确认 image_base64/title/exe 不进任何日志（`tracing` 只打 process_name/"screen captured"）。
- [ ] H6. grep 确认无图像落盘路径（无 fs::write/File::create 涉及截图/PNG/image）。
- [ ] H7. 关闭 app 不留残留（无截图线程/句柄泄漏）。
- [ ] H8. 逐条核对 prd.md AC。

**验证命令**：
```bash
cd src-tauri && cargo test                       # 含 change_detector + run_perception 全绿
cd src-tauri && cargo test -- --ignored          # live（capture_window + encode base64）
cd src-tauri && cargo clippy --all-targets -- -D warnings
pnpm build
pnpm tauri dev                                    # 端到端（人工，Alt-Tab + 黑名单 + 暂停）
```

## 验收对照
见 design.md 第七节。

## 回滚点
A（事件总线）、B（change_detector）、C（screen_capture）、D（run_perception 整合）都是独立单元，可分别提交。

## Sub-agent 调度备注
- 实现 dispatch `trellis-implement`（带 prd/design/implement + jsonl manifest）。
- 验证 dispatch `trellis-check`。
- live capture_window 测试 + `pnpm tauri dev` 端到端需主会话/用户跑（手动切窗口/触发黑名单）。
