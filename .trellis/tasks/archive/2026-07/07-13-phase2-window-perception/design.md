# Design — 阶段2：屏幕感知（活动窗口检测）

> 配套 `prd.md`。本文档只讲技术设计（边界、契约、数据流、取舍），执行清单见 `implement.md`。
> 核心技术已由 spike 验证（见 `research/spike-active-window.md`）：用 `windows` crate 调 Win32 拿活动窗口。

## 一、模块地图

新增（`src-tauri/src/` 下）：

```
perception/
├── mod.rs            # 对外门面：ActiveWindow、Scene、classify_scene、spawn_perception（消费 hook 事件）、敏感窗口过滤
├── window_tracker.rs # get_active_window() / get_window_info(hwnd)——Win32 安全封装（spike 代码迁来）
├── foreground_hook.rs # Win32 hook：专用线程 + SetWinEventHook(EVENT_SYSTEM_FOREGROUND) + 消息循环 + channel 桥接到 tokio
└── trigger.rs        # 去抖/变化判定：hook 可能重复触发同一窗口，仍需去抖
commands.rs           # 新增 set_perception_paused 命令 + perception bridge（bus→Tauri 事件）
event_bus.rs          # Event 枚举新增 WindowFocused 变体 + WindowFocusedData
lib.rs                # 装配：起 perception 轮询 + bridge，注册命令/状态
```

前端：`src/components/PerceptionIndicator.tsx`（新）+ `src/App.tsx` 接入 + `src/types.ts` 补 PerceptionUpdate 类型。

## 二、数据模型

### `ActiveWindow`（perception 内部）

```rust
pub struct ActiveWindow {
    pub process_name: String,      // exe 文件 stem，如 "Code" / "chrome" / "WindowsTerminal"
    pub title: String,             // 窗口标题（敏感，不进日志、默认不发给前端）
    pub exe_path: Option<String>,  // 完整 exe 路径（内部/调试用，不发前端）
    pub pid: u32,
}
```

### `Scene`（场景判别，architecture 4.2 window_tracker 的职责）

```rust
#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Scene { Coding, Browsing, Reading, Terminal, FileExplorer, Communication, Unknown }
```
`classify_scene(process_name) -> Scene`：小写匹配一张内置表（code/cursor→Coding；chrome/msedge/firefox→Browsing；acrobat/sumatrapdf/winword→Reading；windowsterminal/powershell/cmd/wezterm→Terminal；explorer→FileExplorer；wxwork/dingtalk/wechat/qq→Communication；其余→Unknown）。表后续可配置化。

### 事件总线新增

```rust
pub enum Event {
    WindowFocused(WindowFocusedData),   // 新（2a 产生）
    ScreenPerceived(ScreenPerceivedData), // 2b 填（带 image）
    SystemState(SystemStateData),
    ModuleAction(ModuleActionData),
    ChatMessage(ChatMessageData),
}
pub struct WindowFocusedData {
    pub process_name: String,
    pub title: String,
    pub exe_path: Option<String>,
    pub pid: u32,
    pub scene: Scene,
}
```
`WindowFocused` 走 broadcast（**可丢**——旧的窗口切换过时无所谓），与阶段1 一致。

### 前端 UI 载荷（Tauri 事件 `perception-update`，**UI 安全**）

```rust
// 只发 UI 需要的、非敏感的字段——不发 title、不发 exe_path。
pub struct PerceptionUpdatePayload {
    pub process_name: String,
    pub scene: Scene,
    pub paused: bool,
    pub blocked: bool,   // 命中敏感黑名单时 true（前端显示"敏感窗口已隐藏"）
}
```

## 三、数据流

```
foreground_hook（专用 OS 线程）
  → SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)
  → PeekMessage 循环；前台窗口切换时回调拿到新 hwnd
  → 回调 try_send(hwnd) 到 tokio mpsc（回调要快，满了就丢——可丢语义）
spawn_perception（async 任务，消费 hook 的 hwnd 流）
  → 启动时先 get_active_window() 播种当前前台（hook 不报初始状态）
  → 收到 hwnd → window_tracker::get_window_info(hwnd)
       → None（窗口已失效）：跳过
       → Some(win)：trigger::changed(&win, &last)？不变 → 跳过
            → paused？发 perception-update{paused:true}，跳过
            → 命中敏感黑名单 → 发 perception-update{blocked:true}
            → 正常 → EventBus.publish(WindowFocused(win)) + 更新 last
perception bridge（订阅 bus）
  → 收到 WindowFocused → 发 Tauri 事件 perception-update{process_name, scene}
前端 PerceptionIndicator
  → listen("perception-update") → 显示场景 + 进程 + 暂停按钮
  → 点暂停 → invoke("set_perception_paused", {paused:true})
关闭：app 退出 → AtomicBool 置位 → hook 线程 PeekMessage 循环退出 + UnhookWinEvent → join，不留孤儿
```

**为什么 bus 上发全量、给前端发精简**：bus 服务未来 Rust 模块（code_advisor 要 process/scene；2b 的视觉要 title 做上下文），是内部可信通道；前端是展示层 + 跨 IPC，按 reliability 2.5 最小化暴露（默认不发 title/exe）。

## 四、关键设计决策

### 4.1 事件驱动：SetWinEventHook（非轮询）
用 Win32 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)`——前台窗口一切换，OS 主动通知。事件驱动、闲时零开销、无轮询延迟。spike 已验证（`research/spike-foreground-hook.md`）。

代价是线程模型（一次做对）：
- **专用 OS 线程**：OUTOFCONTEXT 事件经"安装 hook 的线程"的消息队列投递，该线程必须跑消息循环。用 `std::thread::spawn` 起专用线程装 hook + `PeekMessage` 循环（spike 验证 PeekMessage 会派发 win 事件，无需 GetMessage 阻塞 + 无需 DispatchMessage）。
- **回调要快**：`WinEventProc` 只 `try_send(hwnd)` 到 `tokio::sync::mpsc`（满了丢，可丢语义），不做重活；重活（GetWindowText/pid/exe/分类/黑名单/publish）在 async 任务做。
- **桥接到 tokio**：`tokio::sync::mpsc`，回调 `try_send`（非阻塞），async 端 `recv`。
- **播种初始状态**：hook 不报"启动时已存在的前台窗口"，async 任务启动时先 `get_active_window()` 拿一次。
- **关闭**：`Arc<AtomicBool>` shutdown 标志 → hook 线程 PeekMessage 循环退出 → `UnhookWinEvent` → join，不留孤儿。

复杂度比轮询高（多线程 + 消息循环 + 同步/异步桥接 + 生命周期），但感知层是长期常驻组件，事件驱动是更对的地基，一次做对避免返工。

### 4.2 去抖：只在变化时触发
`trigger::changed`：比较 `process_name + title`（或 pid）与上次。相同则不发（避免刷屏）。前台窗口没换就不重复广播。

### 4.3 隐私（reliability 2.5 精简版）
- **不进日志**：`tracing` 只打 `process_name` / "window changed"，**绝不打 title/exe_path**。grep 确认（AC）。
- **不落盘**：窗口信息只在内存 + 经事件给前端精简载荷；不写文件/DB。
- **敏感黑名单**：内置关键字集（密码管理器：keepass/1password/lastpass；银行/支付：银行/工行/招行/alipay；隐私浏览：incognito/private）。命中 `title` 或 `exe_path` 时**不 publish 全量**，只发 `perception-update{blocked:true}`。后续可配置化。
- **暂停开关**：`Arc<AtomicBool>`，`set_perception_paused` 命令翻转；轮询里检查，暂停时只发 `{paused:true}`、不检测。前端按钮随时可关 + 状态可见。

### 4.4 bridge 模式（bus 作为脊柱）
perception loop 只 publish 到 bus；单独的 bridge 任务订阅 bus → 发 Tauri 事件给前端。这样 perception 是唯一生产者、bus 是解耦脊柱，前端只是一个订阅者。未来模块也订阅 bus，不重复造。

### 4.5 跨平台编译
`get_active_window` 在 `#[cfg(not(windows))]` 下返回 `None`（轮询空转），保证非 Windows 也能编译；功能只在 Windows 生效（MVP 只验 Windows）。

## 五、依赖变更

- `windows = "0.62"`，features `Win32_UI_WindowsAndMessaging, Win32_Foundation, Win32_System_Threading`（spike 已加，spike example 用）。
- 无新增前端依赖（`@tauri-apps/api/event` 的 `listen` 已在 `@tauri-apps/api` 里）。

## 六、取舍与明确推迟项

| 决策 | 选择 | 理由 |
|---|---|---|
| 检测方式 | 官方 `windows` crate 调 Win32（非 wrapper） | wrapper 在镜像源找不到；官方 crate 稳定、拿得到完整 exe 路径 |
| 触发 | `SetWinEventHook` 事件驱动（非轮询） | 长期常驻组件一次做对；闲时零开销、无延迟；代价是多线程+消息循环+channel 桥接（spike 已验证） |
| 事件 | 新增 `WindowFocused`（不复用 ScreenPerceived） | 语义分离：窗口切换(2a) ≠ 屏幕内容感知(2b 带 image) |
| 场景判别 | Rust 内置小表 `classify_scene` | architecture 把场景判别归 window_tracker；后续可配置 |
| 前端载荷 | 只发 process_name + scene（不发 title/exe） | reliability 2.5 最小暴露 |
| 黑名单 | 内置关键字集，本期硬编码 | 最小版；配置化推迟 |
| 截图/变化检测 | 不做 | 2b |

## 七、AC 对照

| AC | 实现 |
|---|---|
| 切到 VSCode→指示器显示 | window_tracker + bridge + PerceptionIndicator |
| 焦点切换触发、不变不重发 | trigger::changed 去抖 + 单测 |
| 可丢语义 + 单测 | WindowFocused 走 broadcast（复用阶段1 的 droppable 测试范式） |
| 暂停开关 | set_perception_paused 命令 + AtomicBool + 前端按钮 |
| 标题不进日志/不落盘 | tracing 只打 process_name；grep 确认 |
| hook 不阻塞/丢事件妥善 | 回调 try_send 不阻塞消息循环；满了可丢（可丢语义）；专用线程 + async 任务分离 |
| Win32 检测可用 | spike 已验证 ✓（窗口数据 + hook 链路全通） |
