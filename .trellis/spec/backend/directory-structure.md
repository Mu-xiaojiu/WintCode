# Directory Structure

> Rust 后端（Tauri 主进程）代码组织。当前覆盖：事件总线 + brain_bridge 网关 + 屏幕感知 + 记忆子系统（SQLite 持久化 + 分辨率衰减窗口）。

## 目录布局

```
src-tauri/
├── Cargo.toml              # 依赖；windows crate 的 Win32 features 在这里；xcap/image/base64（截图）；keyring（凭据）；rusqlite（记忆）
├── tauri.conf.json
└── src/
    ├── main.rs             # bin 入口，只调 aihelper_lib::run()
    ├── lib.rs              # run()：tracing 初始化、AppState 装配、Tauri Builder、生命周期钩子
    ├── error.rs            # AppError（thiserror）+ Result 别名
    ├── event_bus.rs        # EventBus（tokio broadcast）+ Event 枚举 + 各 *Data
    ├── commands.rs         # #[tauri::command] + AppState + 流式/事件载荷类型 + brain settings CRUD + 对话历史
    ├── perception/         # 屏幕感知：window_tracker / foreground_hook / trigger（2a）+
    │                       # screen_capture / change_detector（2b）+ mod 门面
    ├── brain_bridge/       # LLM 网关桥接（sidecar / rpc_client / protocol / config / credentials / gateway/）
    └── memory/             # 记忆子系统：store（SQLite）/ session（窗口+摘要）/ summary（LLM 增量摘要）
```

## 模块组织约定

- **每个子系统 = 一个目录 + `mod.rs` 门面**：门面声明子模块、re-export 公开 API；外部只走门面，不直接捅内部文件。见 `perception/mod.rs`、`brain_bridge/mod.rs`。
- **跨模块依赖走门面 re-export**，避免反向依赖（如 `perception` 用 `event_bus::Scene`，不反向）。`perception/mod.rs` 顶部 `pub use` 体现了这点。
- **对外类型放最底层**：事件数据类型（`Scene`、`WindowFocusedData`、`ChatMessageData`）定义在 `event_bus.rs`，上下游都从这里取，避免循环依赖。
- **新子系统**：新建目录 + `mod.rs` 门面 + 在 `lib.rs` 加 `mod <name>;`。参考 `perception/` 或 `brain_bridge/` 的结构。

## 命名

- 文件/目录：`snake_case`（`window_tracker.rs`、`foreground_hook.rs`）。
- 子系统目录用领域名（`perception`、`brain_bridge`），不用技术名。

## 示例

- 模块门面 + re-export：`src/perception/mod.rs`、`src/brain_bridge/mod.rs`、`src/memory/mod.rs`
- 事件类型集中定义：`src/event_bus.rs`
- Tauri 装配 + 生命周期：`src/lib.rs`
