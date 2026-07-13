# Implement — 阶段1：事件总线与 Pi 桥接

> 配套 `prd.md` + `design.md`。本文件是有序执行清单。每个阶段结束跑该阶段的验证命令；过评审门再进下一阶段。

## 实现顺序（自底向上，按依赖排）

### 阶段 A：地基（依赖 + 错误类型）
- [ ] A1. `src-tauri/Cargo.toml` 加依赖：`tokio`(features: process/sync/io-util/macros/rt-multi-thread/time)、`thiserror`、`anyhow`、`tracing`、`tracing-subscriber`(env-filter)
- [ ] A2. 建 `src-tauri/src/error.rs`：`AppError` 枚举（见 design 第六节）
- [ ] A3. `cargo build` 通过（确认依赖能编译）

**验证**：`cd src-tauri && cargo build`
**评审门 G1**：编译过、依赖版本解析正常。

### 阶段 B：事件总线（无外部依赖，可独立验证）
- [ ] B1. 建 `src-tauri/src/event_bus.rs`：`Event` 枚举（四类，ChatMessage + 三个前瞻占位）、`EventType`、`EventBus`（`broadcast::Sender`，容量 256）、`subscribe()`、`publish()`
- [ ] B2. ChatMessage 的 publish 处加 `TODO(memory)` 注释（见 design 2.2）
- [ ] B3. 单测：droppable 语义——连发 > 容量条 ScreenPerceived，lagging receiver 丢旧消息
- [ ] B4. 单测：subscribe/publish 基本收发

**验证**：`cd src-tauri && cargo test event_bus`
**评审门 G2**：事件总线单测全过。
**回滚点**：event_bus.rs 独立、可单独提交；即使后面 pi 集成卡住，这块价值已落盘。

### 阶段 C：GLM extension 迁移
- [ ] C1. 把 `spike/pi-glm/glm-provider.ts` 复制到 `src-tauri/pi-extensions/glm-provider.ts`（spike 原文件保留）
- [ ] C2. 确认 extension 内容仍是 OpenAI-completions + authHeader + baseUrl(/v1) + `$GLM_API_KEY`（不改逻辑，只迁位置）

**验证**：人工确认文件到位、内容一致。
**评审门 G3**：extension 在新路径、可被 pi `--extension <abs-path>` 加载。

### 阶段 D：Pi 桥接 —— 协议层（无进程依赖，可独立单测）
- [ ] D1. 建 `pi_bridge/mod.rs`（先空 mod 声明）、`pi_bridge/protocol.rs`
- [ ] D2. `protocol.rs`：`OutMsg`（Prompt）、`InMsg`（MessageUpdate/AgentEnd/Response + 未知兜底）、`AssistantMessageEvent`、对外 `RpcEvent`（Delta/End/Error）（见 design 3.3）
- [ ] D3. 单测：用 spike 实测过的真实 JSON 行（message_update text_delta / agent_end / response success=false）做 `serde_json::from_str` round-trip；未知 type 字段不报错

**验证**：`cd src-tauri && cargo test protocol`
**评审门 G4**：协议类型解析真实 pi 输出无误。

### 阶段 E：Pi 桥接 —— JSONL 客户端（关键 AC：\n 分帧）
- [ ] E1. `rpc_client.rs`：`JsonlFramer`（字节缓冲，仅切 0x0A，去尾 \r，utf8 安全）
- [ ] E2. 单测 `JsonlFramer`：
  - 多条记录一次 push → 全部弹出
  - 跨 chunk 的不完整行 → 留在 buf，下次拼齐
  - **JSON 字符串值内含 U+2028 / U+2029 → 不被切分**（AC 关键）
  - `\r\n` → 去 \r
- [ ] E3. `RpcClient`：持 stdin/stdout 句柄；`send_prompt(msg) -> Receiver<RpcEvent>`；reader task 用 JsonlFramer 喂 `serde_json`，映射 `RpcEvent`，EOF/agent_end 关 receiver
- [ ] E4. 集成测试（标 `#[ignore]`，需 GLM_API_KEY + 网络）：真起 `npx pi --mode rpc`，发 prompt，断言收到至少一个 Delta + 一个 End

**验证**：`cd src-tauri && cargo test rpc_client`（live 测试用 `-- --ignored`，见下）
**评审门 G5**：JsonlFramer 单测全过（含 U+2028/U+2029）；live 测试手动跑通。
**回滚点**：protocol + framer 是纯函数级、可独立提交。

### 阶段 F：Pi 桥接 —— 生命周期 + 门面
- [ ] F1. `sidecar.rs`：spawn npx pi（带 extension/provider/model/env）、lazy 启动、reader 探测进程退出、指数退避重启（1→2→4→…上限 30s）、主动 kill 标记
- [ ] F2. `mod.rs`：`PiBridge` 门面（`ensure_started` / `send_prompt`（Mutex 串行）/ `shutdown`），`Arc` 友好
- [ ] F3. 日志：启动/退出/重启次数/退避时长进 `tracing`（**不记 key**）

**验证**：`cd src-tauri && cargo build`；手动：杀掉 pi 子进程，观察 log 里退避重启
**评审门 G6**：编译过；手动验证重启退避不刷屏。

### 阶段 G：命令 + 装配
- [ ] G1. `commands.rs`：`ChatStreamEvent`（Delta/Done/Error）、`send_chat_message(state, message, on_event: Channel)` ——见 design 第四节；publish ChatMessage 到 EventBus
- [ ] G2. `lib.rs`：`AppState{bus, pi_bridge}`、`tracing_subscriber` 初始化、`.manage()`、`invoke_handler![greet, send_chat_message]`、`RunEvent::Exit` 钩子同步 kill pi
- [ ] G3. `cargo build` 通过

**验证**：`cd src-tauri && cargo build && cargo clippy -- -D warnings`
**评审门 G7**：clippy 无 warning；编译通过。

### 阶段 H：最小前端对话界面
- [ ] H1. 改 `src/App.tsx`：输入框 + 发送按钮 + 回复区；用 `@tauri-apps/api/core` 的 `Channel<ChatStreamEvent>` 接收流式 delta，逐字拼到回复区；Done/Error 处理 busy 状态
- [ ] H2. （可选）`ChatStreamEvent` 的 TS 类型在 `src/types.ts` 手工定义，与 Rust `ChatStreamEvent` 对齐
- [ ] H3. 前端类型检查通过

**验证**：`pnpm build`（= tsc + vite build）

### 阶段 I：端到端验收（AC）
- [ ] I1. 设环境变量 `GLM_API_KEY`、`GLM_BASE_URL`（带 /v1）、`GLM_MODEL`（默认 glm-5.2）
- [ ] I2. `pnpm tauri dev`，输入"用一句话介绍你自己"，确认 GLM 流式回复逐字出现
- [ ] I3. 确认 `agent_end` 后回复区停止、可再发下一条
- [ ] I4. 验收 AC 逐条核对（见 prd.md）

**验证命令**：
```bash
# 单测（不含 live pi）
cd src-tauri && cargo test
# live pi 集成测试（需 GLM_API_KEY + 网络）
GLM_API_KEY=... cargo test -- --ignored
# lint + 前端类型
cd src-tauri && cargo clippy -- -D warnings
pnpm build
# 端到端（人工）
pnpm tauri dev
```

## 验收对照（prd.md AC）

| AC | 验证方式 |
|---|---|
| 事件总线分级 + 单测 | G2（cargo test event_bus） |
| pi spawn + prompt + 流式回复 + agent_end | G5 live 测试 / I2 |
| sidecar 退避重启 | F3 手动杀进程观察 |
| 端到端 UI 流式 | I2 |
| GLM_API_KEY 不落盘/不打日志 | code review（grep 确认 key 不进 log/config） |
| JSONL 按 \n 分帧 + U+2028/2029 测试 | E2 |

## 回滚点总结
- B（事件总线）、D（协议）、E（framer）都是纯逻辑、可独立提交，pi 集成若卡住不影响它们落盘。
- 每个评审门通过即可提交一次，保持小步可回溯。

## Sub-agent 调度备注（主会话用）
- 实现阶段默认 dispatch `trellis-implement`（携带本任务 prd/design/implement + jsonl manifest）。
- 验证阶段 dispatch `trellis-check`（cargo test / clippy / tsc + AC 对照）。
- live pi 测试与端到端 `pnpm tauri dev` 需 GLM_API_KEY，主会话或用户本地跑，不在无凭据的 sub-agent 里跑。
