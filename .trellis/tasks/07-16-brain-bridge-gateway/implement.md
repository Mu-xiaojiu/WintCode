# Implement：大脑通用接入网关（brain_bridge）

> 顺序即依赖顺序。每个阶段结束前有验证点，不满足不进下一段。

## 阶段0：Spike（技术选型验证）✅ 已完成

- [x] 起一个最小 Node 脚本，试装候选1（`@ai-sdk/openai-compatible`），验证：
  - [x] 云端一个供应商（mock 反代，带 Bearer 鉴权）流式对话跑通
  - [x] 本地一个 OpenAI 兼容端点（mock 本地服务，无鉴权）跑通
  - [x] 验证"切换 provider/model 只改配置"——同一份调用代码零改动
- [x] 记录真实结论到 `research/gateway-spike.md`：包名（`ai@4.3.19` +
      `@ai-sdk/openai-compatible@0.1.17`）、版本号、实际调用代码、流式解析细节、
      **关键坑**（`textStream` 静默吞错，必须用 `fullStream`+`onError`）
- [x] 候选1验证通过，无需转候选2
- [x] 回填 `design.md` 「五、技术选型」章节为实际结论
- **验证点**：✅ 云端+本地各一次流式对话跑通，且鉴权失败的错误路径也验证过
  （`fullStream`/`onError` 正确捕获 401，`textStream` 会静默吞掉——已记录为设计约束）

## 阶段1：Node 网关脚本骨架 ✅ 已完成

- [x] 建 `src-tauri/src/brain_bridge/gateway/` 目录，用 `@ai-sdk/openai-compatible`
      （`ai@4.3.19` + `@ai-sdk/openai-compatible@0.1.17`，见 research 结论）实现 `gateway.mjs`
- [x] 实现协议处理：读 stdin 按 `\n` 分帧的 JSONL，解析 `prompt`/`configure` 出向消息，
      写 `delta`/`end`/`error`/`configured` 入向消息（见 design.md 三、）
- [x] **⚠️ 硬约束（spike 实测踩过的坑）：消费 `streamText()` 结果必须用 `fullStream` +
      `onError`，禁止用 `textStream`**——已实现，`error` 类型的 part 映射到 `error` 消息，
      带 `statusCode`/`retryable`
- [x] 错误处理覆盖：未配置 baseUrl、未知 provider 均已验证会正确产出 `error` 消息，
      不静默不卡死（`architecture-reliability.md` 2.1a 要求的鉴权/限流/超时类别待真实
      供应商接入后进一步验证，协议层面的错误传递路径已确认畅通）
- **验证点**：✅ 已完成。用真实的 mock 云端（带鉴权）+ mock 本地（无鉴权）两个端点各测
  一次完整 `configure`→`prompt`→`delta×N`→`end` 往返，另测两个错误路径（未配置 baseUrl /
  未知 provider）均正确返回 `error`+`end`。**过程中发现并修复一个真实 bug**：`stdin.on
  ("end")` 原实现会在 prompt 还没处理完时就 `process.exit(0)`，导致 delta/end 被截断；
  已改为等 `processing` 链 settle 后再退出。完整记录见 `research/gateway-spike.md` 「十、」。

## 阶段2：Rust 侧 `brain_bridge` 模块 ✅ 已完成

- [x] 新建 `src-tauri/src/brain_bridge/protocol.rs`：`OutMsg`/`RpcEvent`/`ChatMessage` 类型
      + `parse_line`（沿用"先解析 Value 再按 type 分发、未知类型跳过"策略，`error` 消息的
      `statusCode`/`retryable` 拼进 `RpcEvent::Error` 的字符串里）
- [x] 新建 `src-tauri/src/brain_bridge/rpc_client.rs`：`JsonlFramer` 照搬
      `pi_bridge::rpc_client` 的实现（分帧逻辑与协议无关），新增 `write_configure`
- [x] 新建 `src-tauri/src/brain_bridge/sidecar.rs`：
  - [x] lazy 启动 + 退避重启（照搬 `pi_bridge::sidecar` 的 `ensure_started` 模式）
  - [x] `configure(base_url, model, provider)` 方法：发 `configure` 消息，不重启子进程
  - [x] `force_respawn()`：密钥变更触发的主动 respawn（区别于崩溃触发的被动重启）
  - [x] 密钥读取：Phase 2 范围内走环境变量继承（对齐 Pi 时代模式，`BRAIN_API_KEY` 只做
        存在性检查，不强制要求存在——本地无鉴权端点是合法场景，与 Pi 强制要求不同）；
        design.md「四、」候选A（系统安全存储/keyring）**留给阶段3**，本阶段先打好
        "spawn 前决定 env 怎么传"这个扩展点（`spawn_gateway`/`build_command`）
- [x] `brain_bridge::mod.rs` 对外门面 `BrainBridge`，`send_prompt(&self, messages: &[ChatMessage])`
- **验证点**：✅ 已完成，且超出原计划范围（原计划只要求单元测试，实际做了三条端到端
  live test，用真实 mock 服务验证了 `BrainBridge` 门面的三个核心方法）：
  - 单元测试：15 个（`parse_line` 已知类型/未知类型跳过、`JsonlFramer` 分帧含
    U+2028/U+2029 边界用例）全部通过
  - **live 测试1**：`send_prompt` 端到端起子进程、流式收 delta+end，通过
  - **live 测试2**：`configure()` 热切验证——先命中云端 mock，`configure()` 切到本地
    mock 后**同一个 pid**（未重启）命中本地 mock，回复内容精确匹配，通过
  - **live 测试3**：`force_respawn()` 验证——respawn 前后 **pid 确实不同**（真实重开
    进程），通过
  - **过程中发现并修复一个真实的时序 bug**：`force_respawn()` 的 kill 是异步的，
    子进程真正退出、reader 检测到 EOF 发生在 `restart_count.store(0)` 之后，reader
    的退出处理逻辑会把这次"主动重启"误判成"崩溃"并把计数加回 1（实测日志曾出现
    `restarts=1` 的误报），导致下次 `ensure_started` 平白多睡 1 秒退避，违背"主动
    重启不受退避惩罚"的设计初衷。**修复**：新增 `intentional_respawn` 原子标志，
    `force_respawn()` 在 kill 前置位，reader task 退出处理时读取并清零该标志，
    读到 true 时不计入 `restart_count`。修复后重跑三条 live test，`restarts=` 日志
    不再出现，问题解除。
  - 全仓回归：`cargo test --lib` 67 passed / 0 failed / 7 ignored，`pi_bridge` 老代码
    未受影响（阶段5才删除）

## 阶段3：设置面板（最简版）✅ 已完成

- [x] 前端新增设置入口：baseUrl / apiKey / model / provider 输入框 + 保存按钮
      （`src/components/SettingsPanel.tsx`，`App.tsx` 加"⚙ 设置"开关按钮）
- [x] 保存按钮触发的 Tauri 命令：非敏感字段变化走 `configure`（`save_brain_settings`），
      apiKey 变化走密钥安全存储 + `force_respawn`
- [x] apiKey 输入框保存后不回显明文——比原计划"显示末4位掩码"更保守，选择完全不回显，
      只显示"已设置"/"未设置"布尔状态（`get_brain_settings` 的 `hasApiKey` 字段）
- [x] **超出原计划**：密钥安全存储用 `keyring` crate（Windows Credential Manager 后端）
      落地，`src-tauri/src/brain_bridge/credentials.rs`；非敏感配置持久化到
      `%APPDATA%\aihelper\brain-config.json`，`src-tauri/src/brain_bridge/config.rs`
      （密钥/非敏感配置物理分离存储，`config.rs` 的落盘类型天生不含 apiKey 字段）
- [x] 新增 Tauri 命令：`get_brain_settings`/`save_brain_settings`/`clear_brain_api_key`
      （`commands.rs`，拆成"薄命令包装 + 可测试的 `_impl` 纯函数"，供集成测试直接调用）
- [x] `AppState` 新增 `brain_bridge: BrainBridge` 字段，`lib.rs` 新增
      `resolve_gateway_script_path`/`resolve_brain_config`（优先读本地配置文件，
      回落环境变量/默认值），退出钩子同步 `brain_bridge.shutdown_sync()`
- **验证点**：✅ 已完成，且验证方式超出"手动跑一遍 UI"——GUI 交互在当前环境无法自动化
  验证（没有人能点按钮），改用更扎实的路径：把命令函数拆成可测试的 `_impl`，写集成测试
  用真实 mock 服务 + 真实 `AppState` 驱动：
  - `get_brain_settings_impl`：正确回显 `BrainBridge` 当前配置
  - `save_brain_settings_impl`：**真实验证**——先命中云端 mock，调用后**同一份配置对象
    确认已更新** + **落盘文件确认写入新值** + **下一轮真实对话确认命中本地 mock**，
    三重验证缺一不可，不是只测"函数返回 Ok"
  - `keyring` crate：`examples/keyring_spike.rs` 手动验证 Windows Credential Manager
    真实可用（写入/读回一致/删除/删除后读取正确报错）；`config.rs` 的
    `load_save_roundtrip_on_real_filesystem` 验证真实文件系统往返
  - **过程中发现并修复两个真实 bug**：
    1. `credentials.rs` 的三个测试原本共享同一个 `TEST_SERVICE`/`TEST_ACCOUNT`
       常量，`cargo test` 默认多线程并发执行时会互相踩踏同一份 Windows Credential
       Manager 条目导致间歇性失败（`--test-threads=1` 掩盖了这个问题）——这与代码
       注释里提到的"`Entry::new()` 内部初始化竞态"是完全不同的两个问题，复核时
       用默认多线程重跑才暴露。修复：每个测试改用独立的 account 名。
    2. `gateway.mjs` 的 `writeMsg` 对 `process.stdout.write` 没有错误防护——测试中
       一次 Rust 侧异常终止（未走温和的 stdin close）导致子进程写 stdout 时撞上
       EPIPE，触发未捕获异常 + libuv 原生断言崩溃（`Assertion failed:
       !(handle->flags & UV_HANDLE_CLOSING)`）。修复：`writeMsg` 加 try/catch，
       `process.stdout` 注册 `error` 监听，写入失败时静默丢弃该消息并记录日志，
       不再让整个网关进程以难看的方式崩溃。
  - 全仓回归：`cargo test --lib` 70 passed / 0 failed / 12 ignored

## 阶段4：接入 `commands.rs`，端到端打通 ✅ 已完成

- [x] `AppState.pi_bridge` → `AppState.brain_bridge`（字段完全替换，不是并存；`lib.rs`
      不再构造 `PiBridge` 实例，`resolve_sidecar_config` 函数已随之移除——`pi_bridge`
      模块源码本身保留到阶段5才物理删除，`mod pi_bridge;` 声明仍在，只是不再被引用）
- [x] `send_chat_message` 改接 `BrainBridge::send_prompt`，传入单条消息包装成
      `Vec<ChatMessage>`（`[ChatMessage::user(message)]`），为
      `07-16-memory-subsystem-mvp` 的多轮上下文接口预留
- [x] `lib.rs` 的 `resolve_sidecar_config` 已删除，`resolve_brain_config`（阶段3已实现）
      承担等价职责：优先读设置面板保存的本地配置文件，回落环境变量/默认值
- **验证点**：✅ 已完成，且验证方式与阶段3一致——GUI 交互在当前环境无法自动化验证，
  改用"拆出 `_impl` 纯函数 + 集成测试驱动真实命令层代码路径"：
  - `send_chat_message` 拆成薄命令包装 + `send_chat_message_impl`
  - 用 `tauri::ipc::Channel::new(closure)` 脱离真实 webview 构造 Channel，驱动真实的
    命令函数体（不是绕过 Tauri IPC 层的白盒测试，而是贴近真实调用形态）
  - **真实验证内容**：用户输入文字 → `send_chat_message_impl` → `brain_bridge` →
    网关子进程 → mock 云端服务（带鉴权）→ 流式收到 9 个 `Delta` + `Done`，经
    `Channel` 真实序列化/反序列化往返（不是直接比较 Rust 值）；拼接后的文本精确匹配
    mock 固定回复；`EventBus` 确认收到用户消息 + 助手回复两条 `ChatMessage` 事件
    （验证 commands.rs 自己的 EventBus 集成逻辑，这部分 `BrainBridge` 单独测试覆盖不到）
  - `ChatStreamEvent` 补充 `Deserialize`（原本只有 `Serialize`，测试需要反序列化验证
    真实序列化往返；纯测试基建，不影响生产路径）
  - 全仓回归：`cargo test --lib` 70 passed / 0 failed / 13 ignored；`npx tsc --noEmit`
    前端类型检查通过

## 阶段5：清理旧代码 ✅

- [x] 删除 `src-tauri/src/pi_bridge/` 整个目录（`mod.rs`/`protocol.rs`/`rpc_client.rs`/`sidecar.rs` 四文件）
- [x] 删除 `src-tauri/pi-extensions/glm-provider.ts`（连同 `pi-extensions/` 目录）
- [x] 删除 `spike/pi-glm/` 整个目录（`glm-provider.ts`/`test-gateway.ps1`/`test-rpc.mjs`）
- [x] 检查 `Cargo.toml`/`package.json` 无 Pi 专属依赖（确认仅注释中提及"pi 子进程"，已改为
      "网关子进程"；无 Pi/GLM 相关 crate 或 npm 包）
- [x] `lib.rs` 移除 `mod pi_bridge;`，编译通过
- [x] 清理 `brain_bridge/` 和 `commands.rs` 中引用 `pi_bridge`/`PiBridge` 的注释（共 9 处，
      改为自描述文档，不再指向已删除的代码）
- [x] 修复 `Cargo.toml` 注释中"spawn pi 子进程"→"spawn 网关子进程"
- **验证点**：
  - `cargo build` 全绿，warnings 从 27 降至 3（3 条均为 `brain_bridge` 的未使用 re-export：
    `ChatRole`、`get_api_key`、`ChatMessage::system/assistant`——属于将来其他模块会用到的公共 API）
  - `cargo test --lib` 54 passed / 0 failed / 12 ignored（pi_bridge 的 16 个测试项已随源码删除）
  - `npx tsc --noEmit` 前端类型检查通过
  - e2e 测试 `send_chat_message_impl_streams_end_to_end_via_brain_bridge` 通过（mock 云端 9 Delta + Done）
  - 全仓库 `src-tauri/src/` 搜索 `pi_bridge`/`PiBridge`/`SidecarConfig` 零残留（仅 `.trellis/` 历史文档和 `docs/` 架构文档中有引用，后者阶段6处理）

## 阶段6：spec 文档更新 ✅

- [x] `.trellis/spec/backend/pi-rpc-protocol.md` → 删除，新建 `brain-rpc-protocol.md`
      （完整重写：JSONL 分帧、事件解析、网关子进程生命周期、keyring 凭据安全、相关代码索引）
- [x] `.trellis/spec/backend/index.md` 链接同步（`pi-rpc-protocol.md` → `brain-rpc-protocol.md`，描述更新）
- [x] `.trellis/spec/backend/directory-structure.md` 更新（pi_bridge/pi-extensions → brain_bridge）
- [x] `.trellis/spec/backend/error-handling.md` 更新（AppError variant 文案 + 代码引用改为 brain_bridge）
- [x] `.trellis/spec/backend/logging-guidelines.md` 更新（日志示例 + 代码引用改为 brain_bridge）
- [x] `.trellis/spec/backend/quality-guidelines.md` 更新（research 引用改为 gateway-spike.md）
- [x] `docs/architecture.md` / `docs/architecture-brain.md` 顶部添加迁移声明（Pi 已移除，全面重写待项目重新设计）
- **验证点**：`.trellis/spec/backend/` 搜索 `pi_bridge`/`PiBridge`/`SidecarConfig`/`pi-rpc` 零残留

## 回滚点

- 阶段0-1（spike + 网关脚本骨架）失败不影响现有 Pi 链路，可以随时中止不产生破坏性影响
- 阶段2-4 一旦开始改 `commands.rs`/`lib.rs`，建议开单独分支，保证主线在切换完成前仍可回退到
  Pi 版本（`git revert` 到阶段5之前的提交即可恢复）
- 阶段5（删除 pi_bridge）应在阶段4验证点通过、端到端可用后才执行，不要提前删
