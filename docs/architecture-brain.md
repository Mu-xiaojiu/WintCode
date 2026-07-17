# AIHelper 架构 · Brain 网关

> `brain_bridge` 是当前唯一 LLM 出口。文字聊天、Companion 和记忆摘要共用同一个 `BrainBridge`；Voice 尚未接线。

## 1. 当前拓扑

```text
commands / companion_reactor / memory::summary
                    │ Vec<ChatMessage>
                    ▼
             BrainBridge
       prompt_lock + 生命周期管理
                    │ JSONL stdin/stdout
                    ▼
            gateway.mjs
                    │ OpenAI-compatible streaming HTTP
                    ▼
           用户配置的 LLM 端点
```

Rust 侧模块：

- `protocol.rs`：`ChatMessage`、出向 `prompt/configure`、入向 `delta/end/error/configured`。
- `rpc_client.rs`：按字节换行分帧、JSONL 读写和事件解析。
- `sidecar.rs`：lazy spawn、Prompt 串行化、配置热切、主动 respawn、崩溃退避和退出清理。
- `config.rs`：`brain-config.json` 非敏感配置。
- `credentials.rs`：Windows Credential Manager API Key。
- `gateway/gateway.mjs`：调用 `@ai-sdk/openai-compatible`。

## 2. 实际 JSONL 协议

Rust 启动网关时通过环境变量注入初始配置，不存在 `init/ready` 握手。

### Prompt

```json
{"type":"prompt","messages":[{"role":"user","text":"你好"}]}
```

### Configure

```json
{"type":"configure","baseUrl":"https://example.com/v1","model":"model-name","provider":"openai-compatible"}
```

字段缺省表示本次不修改。

### Response

```json
{"type":"delta","text":"你"}
{"type":"delta","text":"好"}
{"type":"end"}
```

错误和配置确认：

```json
{"type":"error","message":"...","statusCode":401,"retryable":false}
{"type":"configured"}
```

协议规范见 `.trellis/spec/backend/brain-rpc-protocol.md`。

## 3. 配置与密钥

### 非敏感配置

`BrainConfig` 包含：

- `base_url`
- `model`
- `provider`

解析优先级：

1. `%APPDATA%/aihelper/brain-config.json`
2. `BRAIN_BASE_URL` / `BRAIN_MODEL` / `BRAIN_PROVIDER`
3. 空默认值，Provider 默认为 `openai-compatible`

运行中修改非敏感配置时，Rust 更新内存配置并发送 `configure` JSONL，不重启子进程。

### API Key

- 设置面板提交的 Key 写入 Windows Credential Manager。
- `spawn_gateway` 启动前读取一次并通过 `BRAIN_API_KEY` 子进程环境变量注入。
- 未设置 Key 时允许启动，以支持本地无鉴权端点。
- Key 不进入 `BrainConfig`、JSON 配置或日志。
- Key 更新/删除后调用 `force_respawn()`，下一轮 Prompt 使用新环境变量。

## 4. 请求模型

`BrainBridge::send_prompt(&[ChatMessage])`：

1. 获取 `prompt_lock`。
2. lazy 启动或恢复网关。
3. 写入一条 Prompt JSONL。
4. 将共享网关事件流转成该调用方独占的 `mpsc::Receiver<RpcEvent>`。
5. 收到 `End/Error` 后释放锁。

当前同一时刻只能有一个 Prompt。文字聊天、摘要和 Companion 会排队，不存在优先级或抢占。

文字聊天使用 Tauri `ipc::Channel` 向前端交付 Delta，避免经过可丢失的 EventBus。

## 5. 子进程生命周期

已实现：

- 首次 Prompt 才启动。
- stdout EOF 后标记 session 死亡。
- 下次请求按 1/2/4/8/16/30 秒上限退避重启。
- 稳定运行超过 30 秒后清空崩溃计数。
- 配置导致的主动 respawn 不计入崩溃次数。
- App `RunEvent::Exit` 调用 `shutdown_sync()`。

尚未实现：

- 单轮 Prompt 超时。
- Cancel/抢占协议。
- 连续崩溃次数熔断。
- 网关健康状态 UI。

## 6. Provider 边界

当前 `gateway.mjs` 只接受：

```text
openai-compatible
```

它可以连接任何真正兼容 OpenAI Chat Completions 语义的端点，但不等于已经实现 Anthropic、Google 等原生协议适配。未知 Provider 会明确报错，不会 fallback。

后续必须二选一：

- 产品只承诺 OpenAI-compatible，删除“原生多供应商”宣传。
- 增加真实 Provider adapter，再宣称多协议供应商支持。

## 7. 当前发布阻塞

开发模式直接运行：

```text
node src/brain_bridge/gateway/gateway.mjs
```

因此依赖：

- 系统 Node.js
- 开发目录
- gateway 本地依赖

`tauri.conf.json` 尚未配置 `bundle.externalBin`，安装包不是自包含的。下一任务 `07-17-release-baseline` 将网关构建为目标平台 sidecar，再由 Tauri 打包。

Tauri external binary 要求 sidecar 文件使用 target triple 后缀；最终验收必须在未安装 Node.js 的干净 Windows 环境进行。

## 8. 优先级

1. 自包含 sidecar 打包与干净环境验收。
2. 网关状态和结构化错误。
3. Prompt timeout/cancel/优先级。
4. 自动化 mock 集成测试。
5. 再决定是否扩展原生 Provider。

*最后更新：2026-07-17*
