# Design — 暂停开关随时可达：全局热键 + 托盘菜单

> 配套 `prd.md`。本文档只讲技术设计，执行清单见 `implement.md`。

## 一、根因回顾（不重复 PRD，只提设计相关的结论）

窗口内按钮点击没到达前端 JS，是 WebView2/Chromium 吞第一次激活点击的平台行为，**不可能靠改 Rust 命令逻辑修**。本设计不碰这个"病灶"，而是给暂停开关追加两条不经过 WebView 点击链路的入口：全局热键（OS 级消息，不依赖窗口焦点）、托盘菜单（原生 Win32 控件渲染，点击直达）。

## 二、真正的设计难点：状态单一来源 + 三入口同步

现状 `PerceptionIndicator.tsx` 的 `paused` 是**纯前端本地状态**（按钮点击时乐观翻转，命令本身不 emit），代码注释里写明这是刻意设计——避免 `perception-update` 事件回灌造成竞态。这个设计在"只有一个入口"时没问题，但现在多了全局热键和托盘两个**后端主动触发**的入口，前端必须有办法感知到"状态被别的入口改了"，否则会出现"托盘菜单已经暂停了，窗口里按钮还显示'暂停'（没变成'恢复'）"这种界面-实际不一致。

**解决方案**：新增一个专门的 Tauri 事件 `perception-paused-changed`（只携带 `{ paused: bool }`），**任何入口触发状态变化后都发这个事件**，前端只订阅它作为暂停状态的唯一数据来源。

- 窗口按钮：点击 → `invoke(set_perception_paused)` → 命令翻转状态 + emit 事件 → 前端收到事件更新显示（不再需要本地乐观翻转，事件延迟在同进程 IPC 下可忽略，简化代码 + 消除"按钮本地状态 vs 事件"两套真相源的隐患）。
- 全局热键：触发 → Rust 侧直接翻转 + emit 事件 → 前端收到事件更新（无命令调用，纯后端发起）。
- 托盘菜单：点击 → Rust 侧翻转 + 更新菜单项文案 + emit 事件 → 前端收到事件更新。

三个入口共享同一个"翻转 + 广播"函数，不重复写三份逻辑。

## 三、模块地图

```
src-tauri/src/
├── commands.rs        # 改：set_perception_paused 复用共享翻转函数；新增 PerceptionPausedChangedPayload
├── tray.rs             # 新：build_tray(app) -> 建托盘图标 + 菜单（暂停/恢复 + 退出）+ 菜单点击处理
├── shortcuts.rs         # 新：register_pause_shortcut(app) -> 注册全局热键 + 触发处理
├── lib.rs               # 改：注册 global-shortcut 插件、调 build_tray/register_pause_shortcut、
│                         #     AppState 或独立 managed state 持有托盘菜单项句柄
Cargo.toml               # 改：tauri 依赖加 tray-icon feature；新增 tauri-plugin-global-shortcut
capabilities/default.json # 改：加 global-shortcut 插件所需权限
src/types.ts              # 改：新增 PerceptionPausedChanged 类型
src/components/PerceptionIndicator.tsx  # 改：paused 状态改为订阅 perception-paused-changed 事件驱动
```

## 四、数据模型

### 共享翻转函数（新，`commands.rs`）

```rust
/// 翻转暂停状态并广播给前端；三个入口（命令/热键/托盘）唯一调用点。
/// 返回翻转后的新状态，调用方（如托盘）可能还需要用它更新菜单文案。
pub fn toggle_paused(app: &tauri::AppHandle, state: &AppState) -> bool {
    let new_paused = !state.paused.load(Ordering::SeqCst);
    state.paused.store(new_paused, Ordering::SeqCst);
    tracing::info!(paused = new_paused, "perception paused state changed");
    let _ = app.emit("perception-paused-changed", PerceptionPausedChangedPayload { paused: new_paused });
    new_paused
}
```

`set_perception_paused` 命令签名保留（前端仍可显式设成某个值，不只是翻转），内部改成：算出目标值后与当前值比较，不同则走翻转+广播；避免"设成当前已有的值"时空发事件。

```rust
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionPausedChangedPayload {
    pub paused: bool,
}
```

### 托盘状态（新，`tray.rs`）

托盘菜单的"暂停/恢复"项文案需要能被后续更新（状态由热键/命令改变时，托盘菜单文案也要同步刷新，不能只在托盘自己被点击时更新）。用 `tauri::tray::TrayIconId` + 菜单项句柄存进 `Arc<Mutex<Option<MenuItem<Wry>>>>`，仿 `lib.rs` 现有 `hook_handle_slot` 的 slot 模式，在 `AppState` 里新增一个字段持有：

```rust
pub struct AppState {
    pub bus: EventBus,
    pub pi_bridge: PiBridge,
    pub paused: Arc<AtomicBool>,
    /// 托盘"暂停/恢复"菜单项句柄，供任意入口翻转状态后刷新菜单文案（新）。
    pub tray_toggle_item: Arc<Mutex<Option<tauri::menu::MenuItem<tauri::Wry>>>>,
}
```

`toggle_paused` 翻转后，若 `tray_toggle_item` 已设置，同步调 `.set_text(...)` 刷新文案——这样无论从哪个入口触发，托盘菜单显示的文案都保持准确（对应 AC「菜单项文案随状态切换」不局限于"托盘自己触发"这一种情况）。

## 五、数据流

```
【入口 A：窗口按钮】（现有，行为不变，只是不再用本地乐观状态）
PerceptionIndicator 点击 → invoke(set_perception_paused, {paused: !current})
  → 命令：目标值 != 当前值？ → toggle_paused(app, state)
    → AtomicBool 翻转 + tray 菜单文案刷新（若有）+ emit perception-paused-changed
  → 前端：监听 perception-paused-changed → setState

【入口 B：全局热键】（新）
用户按 Ctrl+Alt+P（任意窗口焦点状态下，OS 级消息，不经过 WebView）
  → global-shortcut 插件回调 → toggle_paused(app, state)
    → 同上：AtomicBool 翻转 + tray 菜单刷新 + emit 事件
  → 前端收到事件更新（此时应用窗口很可能仍在背景，但下次切回来看到的就是最新状态）

【入口 C：托盘菜单】（新）
右键托盘图标 → 点击"暂停感知/恢复感知" → 菜单事件回调 → toggle_paused(app, state)
  → 同上
托盘菜单"退出" → app_handle.exit(0) → 触发已有 RunEvent::Exit 清理（hook shutdown + pi kill，复用现有代码，不新写）
```

**为什么不用 `ScreenPerceived`/`WindowFocused` 那条 bus 广播链路**：暂停状态变化频率低、是纯 UI 同步需求，不涉及"多个未知 Rust 端订阅者"的场景（现有 `EventBus` 是给 perception/未来模块用的领域事件），用 Tauri 自带的 `app.emit` 直接点对点通知前端更符合这次"信息只需要从 Rust 到 WebView"的实际需求，避免不必要地牵扯 `event_bus.rs` 的领域事件枚举。

## 六、关键设计决策

| 决策 | 选择 | 理由 |
|---|---|---|
| 状态同步机制 | 新增 `perception-paused-changed` 事件，前端唯一数据源 | 三入口都要能触发状态变化，前端必须有统一感知渠道；复用 `perception-update` 会重新引入现有代码明确避开的竞态 |
| 窗口按钮是否保留本地乐观翻转 | **去掉**，改为纯粹依赖 `invoke` + 事件回显 | 现在事件是权威源，本地乐观状态反而可能与"其他入口刚好也在改"产生显示闪烁；同进程 IPC 延迟可忽略，去掉乐观翻转不会有明显体感变化 |
| 托盘菜单文案更新时机 | 每次 `toggle_paused` 都尝试刷新（不管触发源） | 否则"用热键暂停后再看托盘菜单"会显示过期文案 |
| 全局热键默认值 | `CommandOrControl+Alt+P` | 常见软件较少占用这个组合；后续可配置化留待设置面板阶段（PRD 已列为 out of scope） |
| 退出方式 | 托盘"退出"调 `app_handle.exit(0)`，复用现有 `RunEvent::Exit` 清理 | 不重复写 hook/sidecar 清理逻辑，一处清理对所有退出路径生效 |
| 事件总线还是直接 emit | 直接 `app.emit`，不进 `event_bus.rs` | 纯 UI 同步需求，不是"广播给未知 Rust 订阅者"的领域事件场景 |
| 托盘图标资源 | 复用 `app.default_window_icon()` | 避免新增图标资源管理；本期不要求正常/暂停两套图标（PRD out of scope） |

## 七、跨平台与权限

- `tauri-plugin-global-shortcut`、tray-icon 在非 Windows 也有支持（macOS/Linux），但本项目 MVP 只验证 Windows；非 Windows 若编译遇阻，参照既有 `perception` 模块"`#[cfg]` 空实现"模式兜底，具体是否需要留给 implement 阶段实测判断（design 不预先假设一定需要，因为这两个插件本身设计为跨平台）。
- `capabilities/default.json` 需要新增 global-shortcut 插件权限（具体权限标识符以 `cargo build` 报错提示或插件文档为准，implement 阶段用 `tauri` 生成的 schema 校验，不在 design 阶段猜测拼错的字符串）。

## 八、AC 对照

| AC | 实现 |
|---|---|
| 双屏非聚焦按热键 → 立即暂停 + 指示器同步 | global-shortcut 回调 → `toggle_paused` → emit → 前端订阅 |
| 再按热键恢复 + 指示器同步 | 同上，`toggle_paused` 是幂等翻转 |
| 托盘菜单文案随状态 + 首次点击生效 | 原生菜单控件点击直达，不经过 WebView；`toggle_paused` 内刷新菜单文案 |
| 托盘退出干净 | `app_handle.exit(0)` 触发既有 `RunEvent::Exit` 清理 |
| 窗口按钮原有行为不受影响 | 仍是 `invoke` 触发，只是去掉本地乐观翻转，改依赖事件回显 |
| 三入口状态一致 | 单一 `AtomicBool` + 单一广播事件，无第二套状态 |
| 跨平台编译 | 两个插件本身跨平台设计；MVP 只验证 Windows |
