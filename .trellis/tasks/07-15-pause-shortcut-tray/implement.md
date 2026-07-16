# Implement — 暂停开关随时可达：全局热键 + 托盘菜单

> 配套 `prd.md` + `design.md`。有序执行清单；每阶段跑验证，过门再进下一阶段。

## 阶段 A：依赖 + 权限

- [ ] A1. `cargo add tauri-plugin-global-shortcut`（已 `--dry-run` 确认 rsproxy 可用，v2.3.2）。
- [ ] A2. `Cargo.toml`：`tauri` 依赖加 `features = [..., "tray-icon"]`（`tray-icon` crate 已在 Cargo.lock 依赖树中，只是 feature 未开）。
- [ ] A3. `lib.rs`：`.plugin(tauri_plugin_global_shortcut::Builder::new().build())` 接入插件（放在现有 `tauri_plugin_opener::init()` 旁边）。
- [ ] A4. `capabilities/default.json`：补 global-shortcut 插件权限（跑一次 `cargo build` 看报错/schema 提示确认准确的权限标识符，不要凭记忆拼；可能形如 `global-shortcut:allow-register` / `global-shortcut:default`，以实际 schema 为准）。
**验证**：`cd src-tauri && cargo build`
**门 G1**：依赖装上、插件注册、编译过（此时热键/托盘还没实现逻辑，只是把地基打好）。

## 阶段 B：状态同步基础设施（`toggle_paused` 共享函数）

- [ ] B1. `commands.rs`：新增 `PerceptionPausedChangedPayload { paused: bool }`（`#[serde(rename_all = "camelCase")]`，对齐既有 `PerceptionUpdatePayload`/`ScreenCapturedPayload` 范式）。
- [ ] B2. `commands.rs`：新增 `pub fn toggle_paused(app: &tauri::AppHandle, state: &AppState) -> bool`（design 四）：翻转 `AtomicBool` + tracing info 日志 + emit `perception-paused-changed`；若 `AppState.tray_toggle_item` 已设置，同步刷新菜单文案（先留空占位调用点，B 阶段先不依赖 tray.rs，避免循环依赖——菜单文案刷新逻辑放阶段 D 接入）。
- [ ] B3. `set_perception_paused` 命令改造：比较目标值与当前值，不同才调 `toggle_paused`（避免"设成已有值"时空发事件）；相同则直接返回，不 emit。
- [ ] B4. `AppState` 加字段 `pub tray_toggle_item: Arc<Mutex<Option<tauri::menu::MenuItem<tauri::Wry>>>>`（先加字段占位，`lib.rs` 装配处传 `Arc::new(Mutex::new(None))`；阶段 D 托盘建好后写入实际句柄）。
- [ ] B5. 单测（若可脱离 Tauri runtime 测试新增纯逻辑；`toggle_paused` 依赖 `AppHandle` 不易单测，若无法单测则跳过，改由阶段 H 端到端验收覆盖，注释说明原因）。
**验证**：`cd src-tauri && cargo build`
**门 G2**：`toggle_paused` 编译过，`set_perception_paused` 复用它。

## 阶段 C：全局热键

- [ ] C1. 新建 `shortcuts.rs`：`pub fn register_pause_shortcut(app: &tauri::AppHandle) -> Result<(), ...>`——用 `tauri_plugin_global_shortcut` 的 API 注册 `CommandOrControl+Alt+P`，回调里拿 `AppState`（经 `app.state::<AppState>()`）调 `toggle_paused`。
- [ ] C2. 处理注册失败（热键被其他程序占用等）：`tracing::warn!` 记录，不 panic、不阻塞应用启动（对应 error-handling.md 热路径 log+skip 原则；这属于启动期一次性调用，失败提示用户"热键注册失败，可能被占用"）。
- [ ] C3. `lib.rs`：`mod shortcuts;`，在 `.setup()` 里调 `shortcuts::register_pause_shortcut(&app.handle())`。
**验证**：`cd src-tauri && cargo build`；手动验证需要 `pnpm tauri dev` 起来后按热键（阶段 H 做）。
**门 G3**：编译过，热键注册逻辑就位。

## 阶段 D：托盘图标 + 菜单

- [ ] D1. 新建 `tray.rs`：`pub fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()>`——用 `tauri::tray::TrayIconBuilder` + `tauri::menu::{Menu, MenuItem}` 建菜单：`toggle_item`（初始文案按当前 `AppState.paused` 决定"暂停感知"/"恢复感知"）+ `quit_item`（"退出"）。
- [ ] D2. 菜单事件处理（`on_menu_event`）：匹配 `toggle_item` id → 调 `toggle_paused`；匹配 `quit_item` id → `app.exit(0)`。
- [ ] D3. `toggle_paused` 内补上"若 `tray_toggle_item` 已设置，`.set_text(...)` 刷新文案"这段（阶段 B2 留的占位，这里接上）。
- [ ] D4. `build_tray` 建完菜单后，把 `toggle_item` 句柄存进 `AppState.tray_toggle_item`（经 `app.state::<AppState>()` 拿到共享状态写入）。
- [ ] D5. 图标复用 `app.default_window_icon()`（design 六：不新增图标资源）。
- [ ] D6. `lib.rs`：`mod tray;`，在 `.setup()` 里调 `tray::build_tray(&app.handle())`。
**验证**：`cd src-tauri && cargo build` + `cargo clippy --all-targets -- -D warnings`
**门 G4**：编译过、clippy 无警告；托盘图标逻辑就位。

## 阶段 E：前端状态同步改造

- [ ] E1. `src/types.ts`：新增 `PerceptionPausedChanged { paused: boolean }` 类型（camelCase 对齐）。
- [ ] E2. `PerceptionIndicator.tsx`：新增 `useEffect` 监听 `perception-paused-changed` → `setPaused(e.payload.paused)`。
- [ ] E3. `togglePaused()` 函数改造：去掉本地乐观翻转（`setPaused(next)` 那行删掉），只保留 `invoke("set_perception_paused", { paused: next })`；实际显示更新交给 E2 的事件监听器（`invoke` 成功后 Rust 侧会 emit 事件回显，前端据此更新，避免两套状态来源）。
- [ ] E4. 组件挂载时机检查：`perception-paused-changed` 可能在组件挂载前就已触发（如应用启动瞬间还没建立 listener 时用户已按热键——概率低但需确认不 crash）；若需要初始状态查询，可加一个轻量 Tauri 命令 `get_perception_paused() -> bool` 在挂载时主动拉一次（评估是否必要，若 MVP 阶段"挂载晚一点点"可接受则不加，注释说明取舍）。
**验证**：`pnpm build`（tsc strict 检查）
**门 G5**：编译过。

## 阶段 F：装配收尾

- [ ] F1. 确认 `lib.rs` 里 `mod shortcuts;` `mod tray;` 都已声明，`.setup()` 内调用顺序不影响正确性（`build_tray` 和 `register_pause_shortcut` 互不依赖，顺序随意）。
- [ ] F2. 确认 `RunEvent::Exit` 现有清理逻辑（hook shutdown + pi sidecar kill）在"托盘退出"路径下依然触发——`app.exit(0)` 会走 Tauri 正常退出流程，触发 `.run()` 里注册的 `RunEvent::Exit` 回调，理论上不需要额外代码，implement 时用日志/断点确认一次。
**验证**：`cd src-tauri && cargo clippy --all-targets -- -D warnings`
**门 G6**：clippy 无警告。

## 阶段 G：端到端验收（AC，需人工，主会话/用户跑）

- [ ] G1. `pnpm tauri dev` 启动，把窗口切到背景（点其他应用），按 `Ctrl+Alt+P` → 感知立即暂停；切回 AIHelper 窗口，指示器显示"已暂停感知"。
- [ ] G2. 再按一次热键 → 恢复，指示器同步刷新。
- [ ] G3. 右键托盘图标，看菜单文案（应与当前状态一致）；点击"暂停感知/恢复感知" → 首次点击立即生效（不需要窗口先聚焦），指示器同步。
- [ ] G4. 交替用三个入口（窗口按钮/热键/托盘）多次切换，确认任何时刻三处显示的状态都一致，无"看起来暂停了其实没暂停"。
- [ ] G5. 托盘菜单点"退出" → 应用关闭；任务管理器确认无残留 `aihelper.exe` / pi sidecar 子进程。
- [ ] G6. 复现原始 bug 场景（双屏，AIHelper 在副屏背景，切到主屏其他窗口，再点回 AIHelper 窗口内暂停按钮）：这个路径允许仍然"需要点两次"（PRD 明确不强制修 WebView 吃点击本身），但热键/托盘应该完全绕开这个问题——用这两个新入口操作应做到"零点击浪费"。
- [ ] G7. 逐条核对 `prd.md` AC。

**验证命令**：
```bash
cd src-tauri && cargo build
cd src-tauri && cargo clippy --all-targets -- -D warnings
pnpm build
pnpm tauri dev   # 端到端人工验收（G1-G6）
```

## 验收对照
见 design.md 第八节。

## 回滚点
A（依赖+权限）、B（状态同步基础设施）、C（热键）、D（托盘）相对独立，可分阶段提交；C/D 都依赖 B 的 `toggle_paused`，B 需先于 C/D 完成。

## Sub-agent 调度备注
- 实现 dispatch `trellis-implement`；本环境无独立子代理时，主会话直接按阶段执行。
- 验证 dispatch `trellis-check`。
- 阶段 G 端到端验收（热键实际按键、托盘右键菜单、多屏场景）需主会话/用户手动操作。
