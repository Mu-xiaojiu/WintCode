# Pi RPC 协议接入契约（JSONL）

> 约束所有"驱动 `pi --mode rpc` 子进程"的代码（当前：`src-tauri/src/pi_bridge/`）。
> 内容来自阶段1 实测 + 一次 live 调试（不是文档摘抄）。违反这些契约会导致**静默失败**或解析错误。
> 协议权威来源：pi 包自带 `docs/rpc.md`（npx 缓存里），以及 `archive/.../research/pi-glm-integration.md`。

## 1. JSONL 分帧：只按字节 `\n`（0x0A）切

pi RPC 模式用**严格 JSONL**，`\n` 是唯一记录分隔符。

- **绝不**用 Node `readline` 或任何会把 `U+2028`（0xE2 80 A8）/ `U+2029`（0xE2 80 A9）也当分隔符的方法——这两个字符在 delta 文本里合法出现，误切会让 JSON 解析失败。
- 实现见 `pi_bridge::rpc_client::JsonlFramer`：字节缓冲，只在 `0x0A` 处切，去掉尾部 `\r`（CRLF 兼容）。
- **UTF-8 安全**：`0x0A` 是单字节 ASCII，绝不会落在多字节 UTF-8 序列中间（多字节序列的字节都 ≥ 0x80），所以按 `0x0A` 切天然落在字符边界。
- 必须有针对 `U+2028`/`U+2029` 的单测（见 `rpc_client::tests::unicode_line_separator_in_string_value_not_split`），防止有人改成 readline。

## 2. 事件解析：未知跳过，错误必须冒泡（不能静默）

`pi_bridge::protocol::parse_line` 用"先解析成 `serde_json::Value` 再按 `type` 分发"——为对未知 `type` / 未知子类型友好（跳过而非 serde unknown variant 报错），保证 pi 加字段/加事件不破坏客户端。

**必须处理的事件**（实测，见 rpc.md）：
| 入向消息 | 映射 | 说明 |
|---|---|---|
| `message_update` + `assistantMessageEvent.type=text_delta` | `Delta(String)` | 流式文本增量 |
| `agent_end` | `End` | 本轮结束 |
| `response` + `success:false` | `Error` | 命令被拒 |
| `message_end` + `message.stopReason="error"` | `Error(message.errorMessage)` | **模型调用失败** |
| 其余（`agent_start`/`turn_*`/`message_start`/`message_end`(success) 等） | 跳过 | 未知/非关键 |

**关键契约**：模型调用失败时，pi 把错误放在 `message_end`/`turn_end` 的 `message.stopReason="error"` + `message.errorMessage` 里（如 `"422: bad_response_status_code"`）。**必须解析并冒泡成 `Error`**——否则用户只看到空回复、完全不知道出错（违反 architecture-reliability.md 2.1a「失败要有明确反馈，不能静默」）。这是阶段1 live 调试实打实踩到的：最初把 `message_end` 当未知事件跳过，422 就被吞了。

## 3. Provider 网关 gotcha：chat 用 `--no-tools`

**实测发现**：当前 GLM 第三方网关（New API 类，`usage_source:"anthropic"`，疑似 Claude 套壳）**处理不了 pi 默认带 tools 的 agent 请求**——pi 作为 coding agent 默认发 `bash/read/write/edit` 工具集 + 大段系统提示，该网关上游转译时回 `422 bad_response_status_code`。同一网关对**无 tools 的最简请求**正常返回。

- 所以 Phase 1（只要对话）用 pi 的 `--no-tools`（`-nt`）参数发简单请求 → 网关正常。
- 见 `SidecarConfig.enable_tools`（默认 `false` → 加 `--no-tools`）。
- **将来"代码开发手臂"需要工具时**：置 `enable_tools=true`，**且必须换支持 tool-calling 的 provider/网关**——当前这个套壳网关不行。

诊断网关是否有此类问题的脚本：`spike/pi-glm/test-gateway.ps1`（列模型 + 发最简请求）。

## 4. 凭据安全

`GLM_API_KEY` 在 Rust 端**只做存在性检查**（`env::var_os().is_none()`），其值由父进程环境自动继承给 pi 子进程。Rust 从不读 key 的值、不写配置、不进日志/参数。对应 PRD AC「GLM_API_KEY 不落盘/不打日志」。

## 5. 相关代码

- `pi_bridge/rpc_client.rs` — `JsonlFramer`、`write_prompt`、`run_reader`
- `pi_bridge/protocol.rs` — `parse_line` + 事件类型
- `pi_bridge/sidecar.rs` — 子进程生命周期、`SidecarConfig.enable_tools`、spawn 命令
- `pi_bridge/mod.rs` — `PiBridge` 门面
