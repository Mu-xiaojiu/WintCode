# Design — 阶段1：事件总线与 Pi 桥接

> 配套 `prd.md`。本文档只讲技术设计（边界、契约、数据流、取舍），执行清单见 `implement.md`。

## 一、模块地图

新增的 Rust 文件（`src-tauri/src/` 下）：

```
src-tauri/src/
├── main.rs                 # 不变（调 aihelper_lib::run()）
├── lib.rs                  # run()：建 AppState → 注册命令 → 管理 PiBridge 生命周期
├── event_bus.rs            # EventBus + Event 枚举 + EventType
├── error.rs                # 统一错误类型（thiserror）
├── commands.rs             # #[tauri::command] send_chat_message + ChatStreamEvent
└── pi_bridge/
    ├── mod.rs              # PiBridge 门面 + 句柄，对外暴露 send_prompt
    ├── sidecar.rs          # 子进程生命周期：启动 / 监控 / 崩溃重启（退避）
    ├── rpc_client.rs       # stdin/stdout JSONL 异步客户端（含 JsonlFramer）
    └── protocol.rs         # serde 定义 Pi RPC 消息类型
```

GLM provider extension 从 `spike/` 迁到正式位置（它现在是生产代码，不再是试验）：

```
src-tauri/pi-extensions/glm-provider.ts   # 从 spike/pi-glm/glm-provider.ts 迁来
```

`spike/pi-glm/test-rpc.mjs` 保留作协议参考（Node 端因 libuv/Windows bug 不可用，见 research）。

## 二、事件总线设计（`event_bus.rs`）

### 2.1 事件枚举

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    ScreenPerceived(ScreenPerceivedData),  // 可丢
    SystemState(SystemStateData),          // 可丢
    ModuleAction(ModuleActionData),        // 可丢
    ChatMessage(ChatMessageData),          // 不可丢
}
```

- Phase 1 **只产生** `ChatMessage`；其余三个是前瞻占位（数据结构先给最小字段或 `()` 占位），让枚举一次定形，阶段2/3 接入时只填字段、不改枚举/核心。
- `EventType`（`ScreenPerceived` / …）供未来 `Module::handles()` 用，现在先定义枚举。

### 2.2 可靠性分级（对应 architecture-reliability.md 2.4）

**核心取舍**：Phase 1 没有持久化层（记忆/SQLite 是阶段5+），无法做"先落盘再广播"的真正无损。所以分级在 Phase 1 这样落地：

| 事件 | Phase 1 交付路径 | 保证 |
|---|---|---|
| `ChatMessage`（不可丢） | **不靠总线交付给 UI**——对话回复走 Tauri `ipc::Channel`（点对点、无损，见第四节） | UI 一定能收到完整流 |
| `ScreenPerceived` 等（可丢） | `broadcast` 通道，慢订阅者会丢 | 预期行为 |

`EventBus` 本身 = 一个 `tokio::sync::broadcast::Sender<Event>`（容量取较大值如 256，减少误丢）+ `subscribe() -> broadcast::Receiver<Event>`。它的作用是**为后续感知/模块订阅提供解耦总线**；Phase 1 里 ChatMessage 也会 `publish` 上去（供未来模块订阅），但带注释：

```rust
// TODO(memory): ChatMessage 当前在 broadcast 上是 best-effort；等记忆子系统 SQLite 落地，
// 改为 persist-then-broadcast（先写库再广播），见 architecture-reliability.md 2.4。
// Phase 1 对 UI 的无损交付由 commands.rs 的 Tauri Channel 保证，不依赖此处。
```

这样既诚实地实现了"分级"语义（droppable 走 broadcast、有丢失测试；reliable 走独立无损通道），又不伪造一个 Phase 1 用不到的持久化层。

### 2.3 可测试性

- 单测 1（droppable）：向 broadcast 连发 > 容量条 `ScreenPerceived`，一个 lagging receiver 只能收到最近 capacity 条 → 断言"丢了旧的"，证明可丢语义。
- 单测 2（reliable，在 commands 层）：`send_chat_message` 经 Channel 发的全部 delta，前端侧计数 == Pi 实际产出数 → 无损。（这条放集成测试，见 6.2）

## 三、Pi 桥接设计（`pi_bridge/`）

### 3.1 启动方式与 GLM 集成

经 `npx` 起 pi（roadmap"先验证跑通"，打包是阶段4 步骤17）：

```
npx -y @earendil-works/pi-coding-agent \
  --mode rpc --no-session \
  --extension <abs-path>/pi-extensions/glm-provider.ts \
  --provider glm --model <glm-5.2 | env GLM_MODEL>
```

- **Windows**：`Command::new("npx")` 需 `shell-created` 行为——Rust 的 `tokio::process::Command` 直接 spawn（不经 Node/libuv），所以 spike 里 Node 侧的 libuv/Windows bug **不影响我们**（research 踩坑 #2 已确认）。
- **extension 路径**：解析为绝对路径传给 pi（相对路径在 pi 的 cwd 下可能找不到）。dev 期从"项目根/pi-extensions"或 env 解析；先简单实现，配置化留 TODO。
- **GLM_API_KEY**：从环境变量读，传给 pi 子进程的环境（pi 的 `$GLM_API_KEY` 插值会取它）。**绝不写进配置文件、绝不打日志**（AC）。
- **GLM_BASE_URL / GLM_MODEL**：env 可覆盖，有默认。

### 3.2 JSONL 客户端（`rpc_client.rs`）——关键 AC

**分帧规则**：严格按字节 `\n`（0x0A）切分。**不**用任何会识别 U+2028（0xE2 80 A8）/ U+2029（0xE2 80 A9）的方法。delta 文本里可能合法包含这两个字符（JSON 字符串内），错切会导致 JSON 解析失败。

实现：抽一个 `JsonlFramer`（独立可单测）：

```rust
/// 累积字节缓冲，仅在 0x0A 处切出一条记录（再去掉尾部 \r）。
struct JsonlFramer { buf: Vec<u8> }
impl JsonlFramer {
    fn push(&mut self, chunk: &[u8]) { self.buf.extend_from_slice(chunk); }
    /// 弹出所有完整行（按 \n 切），剩余不完整字节留在 buf。
    fn next_lines(&mut self) -> Vec<String> { /* find b'\n', split, strip \r, utf8 */ }
}
```

因为只切 `0x0A`（单字节 ASCII，绝不会落在多字节 UTF-8 序列中间），UTF-8 安全性天然成立。

`RpcClient`：
- 持有子进程的 `ChildStdin` / `ChildStdout` 句柄。
- `send_prompt(message) -> Receiver<RpcEvent>`：写 `{"type":"prompt","message":...}\n` 到 stdin；spawn 一个 reader task，用 `JsonlFramer` 切行 → `serde_json::from_slice` → 匹配 `RpcEvent` → 送进 mpsc receiver；遇到 `agent_end` 或进程 EOF 关闭 receiver。
- 读用 `tokio::io::AsyncReadExt::read_buf` 循环喂给 framer（不用 `AsyncBufReadExt::lines()`，虽然它也只切 `\n`，但用独立 framer 更可控、更易测）。

### 3.3 协议类型（`protocol.rs`）

用 serde 定义双向消息。出向（Rust→pi）：

```rust
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OutMsg { Prompt { message: String } }
```

入向（pi→Rust）——基于 spike 实测的字段，未用到的字段用 `#[serde(flatten)] rest: Value` 兜底，避免 pi 加字段就解析失败：

```rust
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum InMsg {
    MessageUpdate { assistant_message_event: AssistantMessageEvent },
    AgentEnd,
    Response { success: bool, #[serde(default)] error: Option<String> },
    // 未知类型：不报错，跳过（log + 继续），保证前向兼容
}
```

`AssistantMessageEvent` 再按 `type` 区分 `text_delta { delta: String }` 等。映射成对外的 `RpcEvent { Delta(String) | End | Error(String) }`。

单测：拿 spike 里实测过的真实 JSON 行做 serde round-trip。

### 3.4 子进程生命周期（`sidecar.rs`）

- **启动时机**：lazy——首次 `send_chat_message` 时起 pi（避免开了 app 不聊天也常驻 node）。启动后常驻 + 监控。
- **重启**：reader task 检测到进程意外退出（非主动 kill）→ 触发重启，**指数退避**（1s → 2s → 4s → … 上限 30s），避免崩溃循环刷屏（reliability 2.1）。重启次数/退避打 log。
- **app 退出**：主动 kill 子进程，不留孤儿（reliability 2.1 表格"主进程退出带走孤儿子进程"）。用 Tauri 的 `RunEvent::Exit` 钩子。
- **并发**：Phase 1 串行处理 prompt（一次一个对话）。`PiBridge` 内部用 `tokio::sync::Mutex` 串行化 `send_prompt`；第二个请求等第一个 `agent_end`。

### 3.5 PiBridge 门面（`mod.rs`）

```rust
pub struct PiBridge { /* Arc 包裹的内部状态：current child + supervisor handle */ }
impl PiBridge {
    pub async fn ensure_started(&self) -> Result<()>;       // lazy 启动
    pub async fn send_prompt(&self, msg: &str) -> Result<Receiver<RpcEvent>>;
    pub async fn shutdown(&self);                            // app 退出时
}
```

AppState 持有 `Arc<PiBridge>`，命令层通过 `State<AppState>` 取用。

## 四、Tauri 命令 + 流式交付（`commands.rs`）

用 Tauri 2 的 `ipc::Channel` 做无损流式（点对点，不丢）：

```rust
#[derive(Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatStreamEvent {
    Delta { text: String },
    Done,
    Error { message: String },
}

#[tauri::command]
async fn send_chat_message(
    state: State<'_, AppState>,
    message: String,
    on_event: Channel<ChatStreamEvent>,
) -> Result<(), String> {
    let bridge = state.pi_bridge.clone();
    let mut rx = bridge.send_prompt(&message).await.map_err(|e| {
        on_event.send(ChatStreamEvent::Error { message: e.to_string() }).ok();
        e.to_string()
    })?;
    // 同时把用户消息 + 助手回复 publish 到事件总线（供未来模块订阅）
    while let Some(ev) = rx.recv().await {
        match ev {
            RpcEvent::Delta(t) => { on_event.send(ChatStreamEvent::Delta { text: t })?; }
            RpcEvent::End => { on_event.send(ChatStreamEvent::Done)?; break; }
            RpcEvent::Error(m) => { on_event.send(ChatStreamEvent::Error { message: m })?; break; }
        }
    }
    Ok(())
}
```

前端（`@tauri-apps/api/core` 的 `Channel`）：

```ts
const ch = new Channel<ChatStreamEvent>();
ch.onmessage = (e) => {
  if (e.kind === "delta") setReply(r => r + e.text);
  else if (e.kind === "done") setBusy(false);
  else if (e.kind === "error") { setError(e.message); setBusy(false); }
};
await invoke("send_chat_message", { message, onEvent: ch });
```

**为什么用 Channel 而非 Tauri event**：Channel 是调用方专属的点对点流，天然无损、不需要全局事件权限、前端拿到的是结构化 `ChatStreamEvent`。Tauri 全局 event（`emit`/`listen`）适合广播给所有窗口，这里用不上。

**权限**：`send_chat_message` 是自定义命令，注册进 `invoke_handler` 即可，`capabilities/default.json` 无需改（自定义命令不走 capability 网关；子进程是 Rust 侧直接 spawn，不需要 `tauri-plugin-shell`）。

## 五、AppState 装配（`lib.rs`）

```rust
pub struct AppState {
    pub bus: EventBus,
    pub pi_bridge: Arc<PiBridge>,
}

pub fn run() {
    tracing_subscriber::fmt().with_env_filter(...).init();
    let bus = EventBus::new();
    let pi_bridge = Arc::new(PiBridge::new(/* config: extension path, model, env */));
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState { bus, pi_bridge })
        .invoke_handler(tauri::generate_handler![greet, send_chat_message])
        .build(tauri::generate_context!())
        .expect("error building tauri app")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                // 同步 kill pi 子进程，不留孤儿
                // (block_on pi_bridge.shutdown() 或 store handle 提前 drop)
            }
        });
}
```

注意：`.run()` 回调里拿同步关闭句柄，需在 builder 前把 `Arc<PiBridge>` clone 进闭包。

## 六、错误模型（`error.rs`）

`thiserror` 定义类型化错误：

```rust
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("pi sidecar spawn failed: {0}")] Spawn(String),
    #[error("pi process exited unexpectedly (code={code:?})")] ProcessExited { code: Option<i32> },
    #[error("jsonl parse error: {0}")] Jsonl(#[from] serde_json::Error),
    #[error("pi rpc error: {0}")] Rpc(String),
    #[error("io: {0}")] Io(#[from] std::io::Error),
}
```

命令边界 `AppError → String`（Tauri 命令返回 `Result<_, String>`）；前端展示友好文案。**key 不进任何日志。**

## 七、依赖变更

### Cargo.toml 新增
| 依赖 | 用途 | features |
|---|---|---|
| `tokio` | 异步运行时、进程、sync、io | `["process","sync","io-util","macros","rt-multi-thread","time"]` |
| `anyhow` | 内部便捷错误传播（可选） | — |
| `thiserror` | 类型化错误 | — |
| `tracing` + `tracing-subscriber` | 结构化日志（sidecar 生命周期/jsonl 错误可观测，reliability 2.7） | `env-filter` |

（`serde` / `serde_json` / `tauri` 已有。）

### 前端
无新增依赖——`Channel` 已在 `@tauri-apps/api/core`，流式渲染用 `useState`。

## 八、取舍与明确推迟项

| 决策 | 选择 | 理由 |
|---|---|---|
| pi 启动 | `npx`，lazy | roadmap"先验证跑通"；打包是阶段4 |
| ChatMessage 无损 | Tauri Channel（非总线持久化） | Phase 1 无 SQLite，不伪造持久层；Channel 已是真无损 |
| 事件枚举 | 一次定形四类 | 避免后续改枚举牵动核心 |
| 并发 prompt | 串行（Mutex） | Phase 1 单对话场景，简单 |
| ts-rs 类型生成 | 不做，手工同步 | 三个 enum 手工同步成本低，ts-rs 工程化推迟 |
| 日志 | `tracing` 轻量 | 满足 reliability 2.7 最低可观测，不引遥测 |
| Pi 无人值守确认 | 不做 | Phase 1 是用户主动发消息，reliability 2.6 留给模块层 |

## 九、数据流总览（Phase 1 端到端）

```
前端输入 "你好" 
  → invoke("send_chat_message", {message, onEvent: Channel})
  → commands.rs: bridge.send_prompt("你好")
  → pi_bridge: (lazy) spawn npx pi --mode rpc --extension glm-provider.ts ...
  → rpc_client: stdin.write({"type":"prompt","message":"你好"}\n)
  → pi (GLM) 流式返回:
       stdout → JsonlFramer(\n 切) → InMsg::MessageUpdate{text_delta} → RpcEvent::Delta
            ... → InMsg::AgentEnd → RpcEvent::End
  → commands.rs: 每个 Delta 经 Channel 发给前端，同时 publish ChatMessage 到 EventBus
  → 前端: ch.onmessage 逐字拼到回复区；Done 结束
```
