# Design：大脑通用接入网关（brain_bridge）

> 状态：**spike 已完成**（见「五、」），技术选型已定型。文中其余未标注"待验证"的开放问题
> （见「九、」）仍留待 implement 阶段处理。

## 一、总体思路：骨架复用，脑子换掉

现有 `pi_bridge/` 分三层：`sidecar.rs`（进程生命周期）、`rpc_client.rs`（JSONL 读写半部）、
`protocol.rs`（消息类型）。这三层解决的是"稳定驱动一个 JSONL RPC 子进程"的通用问题
（lazy 启动、退避重启、按 `\n` 分帧、prompt 序列化），和 Pi 的编码 agent 身份无关。

**保留**：`sidecar.rs` 的生命周期管理模式（`ensure_started` / 退避重启 / `shutdown_sync`）、
`rpc_client.rs` 的 `JsonlFramer`（按字节 `\n` 切，兼容 U+2028/U+2029 不误切的教训）。

**替换**：
1. 子进程里跑的程序：Pi CLI → 自研的轻量 Node 网关脚本（职责单一：多供应商 LLM 调用，
   没有编码工具集、没有 agent 系统提示词）。
2. `protocol.rs` 的消息类型：Pi 的 `message_update`/`agent_end`/`response` 格式是 Pi 私有协议，
   **不沿用**——改成自己定义的最小协议（见下方「三、协议设计」），因为新网关脚本是自己写的，
   不需要迁就 Pi 的事件命名。

## 二、模块结构（新）

```
src-tauri/src/brain_bridge/
├── mod.rs           # 对外门面 BrainBridge（对齐 PiBridge 的角色）
├── protocol.rs       # 自定义 JSONL 消息类型（OutMsg / RpcEvent）
├── rpc_client.rs      # JsonlFramer + reader/writer（基本照搬 pi_bridge 的实现，去掉 Pi 特有部分）
├── sidecar.rs         # 子进程生命周期：lazy 启动、退避重启、configure 热更新、respawn-on-key-change
└── gateway/           # 自研 Node 网关脚本（不是 Rust 代码，是 sidecar 拉起的子进程程序）
    ├── package.json
    ├── gateway.mjs     # 入口：读 stdin JSONL，按 provider 分发，写 stdout JSONL
    └── providers/      # 若走"自己写多协议适配层"的 fallback 方案，各协议适配器放这里
```

## 三、协议设计（Rust ↔ Node 网关，自定义 JSONL）

沿用 `pi-rpc-protocol.md` 验证过的分帧规则（严格按 `\n` 切，不用 Node `readline`，
UTF-8 安全），消息内容自己定义，不迁就 Pi：

**出向（Rust → 网关）**：
```jsonc
// 一轮对话请求。messages 是已经拼好的上下文（含系统提示、历史窗口/摘要——由
// 07-16-memory-subsystem-mvp 负责组装，brain_bridge 不关心这些消息从哪来）。
{"type":"prompt","messages":[{"role":"system","text":"..."},{"role":"user","text":"..."}]}

// 非敏感配置热更新：baseUrl/model/provider 种类变化时发这条，网关内部切换，
// 不需要重启子进程。
{"type":"configure","baseUrl":"...","model":"...","provider":"openai-compatible"}
```

**入向（网关 → Rust）**：
```jsonc
{"type":"delta","text":"..."}          // 流式文本增量
{"type":"end"}                          // 本轮结束
{"type":"error","message":"..."}        // 出错（鉴权失败/超时/限流/端点不可达等，见 architecture-reliability.md 2.1a）
{"type":"configured"}                   // configure 消息已生效的确认
```

**归一化为 Rust 侧的 `RpcEvent`**（与现有 `pi_bridge::protocol::RpcEvent` 同构，消费方
`commands.rs` 几乎不用改）：
```rust
pub enum RpcEvent {
    Delta(String),
    End,
    Error(String),
}
```

未知 `type` 一律跳过（沿用 Pi 时代"前向兼容，不因新增字段/事件类型报错"的策略）。

## 四、密钥流转（安全边界，硬约束）

延续 Pi 时代的"Rust 从不读取密钥值"模式，但要应对一个新场景：Pi 时代密钥来自**用户手动设的
OS 环境变量**，Rust 只需 `env::var_os().is_none()` 判断存在与否；这次要支持**设置面板里粘贴
密钥**，密钥必然要经过一次 Tauri 命令从前端传到 Rust 进程内。

**约定**：
1. 设置面板提交密钥 → Rust 命令**接住这一次明文**，但**不写日志、不进配置文件明文**，
   立即做以下二选一（设计阶段需要用户确认哪种，本 design 先给出两个候选）：
   - **候选A（推荐）**：立即转存到系统安全存储（Windows Credential Manager，候选库
     `keyring` crate，**待 spike 验证跨平台行为**），Rust 内存中的明文变量随即 drop；
     每次要 spawn/respawn 网关子进程前，从安全存储读一次、通过子进程的 `env` 设置传入，
     读完立即 drop，不额外持有。
   - **候选B（更简单，安全性弱一档）**：写入本地配置文件但脱敏展示（UI 只显示末4位），
     文件权限收紧（仅当前用户可读）。**不推荐作为最终方案**，仅在候选A技术验证失败时兜底。
2. 密钥变化（不管来自候选A还是候选B）→ 触发子进程 respawn（复用现有退避重启机制的"主动
   触发"路径，不等崩溃）；子进程用新的 `env` 重新 spawn，读到新密钥。
3. **respawn ≠ 重启应用**：只是这个轻量 Node 网关子进程重开一次（预期 <100ms 级，具体数字
   spike 阶段量一下），Rust 主进程、UI、对话历史全程不受影响。
4. 非敏感字段（baseUrl/model/provider）变化 → 走「三、」的 `configure` 消息热更新，
   **不 respawn**。

## 五、技术选型：spike 已完成，候选1验证通过 ✅

> 完整验证过程见 `research/gateway-spike.md`（含可复现脚本）。以下是回填后的定论。

**采纳方案**：`@ai-sdk/openai-compatible`（Vercel AI SDK 生态）。

**实测锁定版本**：`ai@4.3.19` + `@ai-sdk/openai-compatible@0.1.17`（`npm install` 实际解析
结果；implement 阶段可视当时 latest 版本决定是否跟进，这两个版本号是验证过可用的基线）。

**验证通过的核心诉求**：
1. 云端反代形态（带 Bearer 鉴权）流式对话跑通 ✅
2. 本地端点形态（无鉴权，模拟 llama.cpp/Ollama）流式对话跑通 ✅
3. **切换 provider/model 只改 `baseURL`/`apiKey`/`model` 三个配置字段，调用代码零改动** ✅
   ——同一份 `runOnce()` 函数体验证了两种端点，没有任何 if/else 分支判断"这是哪种 provider"。

**⚠️ 必须写进网关脚本实现的关键约束**（spike 实测发现，不是文档摘抄）：
`streamText()` 的 `textStream` 在请求失败（如鉴权 401）时会**静默结束、不抛错**，实测
用错误 API key 打云端 mock，`for await (const delta of result.textStream)` 循环 0 次
迭代直接结束，外层 `try/catch` 完全捕获不到异常。**网关脚本（阶段1）必须改用 `fullStream`
配合 `onError` 回调**，`error` 类型的 part 会给出 `APICallError` 实例，自带 `statusCode`/
`isRetryable` 字段，直接可映射到 `architecture-reliability.md` 2.1a 的故障分类
（401/403 鉴权失败、429 限流、超时等）。如果网关脚本图省事用了 `textStream`，会复现
"鉴权失败时用户只看到助手不说话，和正常网络延迟完全无法区分"这个真实故障模式。

**候选2（fallback，未启用）**：自研最小 OpenAI 协议客户端。候选1验证顺利，暂不需要启用，
保留作为若未来 `@ai-sdk/openai-compatible` 出现无法接受的限制时的备选方向。

**本次 spike 未覆盖、留待后续**：
- 非 OpenAI 协议方言的供应商（如 Anthropic 原生 Messages API）——若未来需要接入，需要
  补一次针对性验证（可能要加 `@ai-sdk/anthropic` 等包）。
- 真实云端服务（用真实 API key）——spike 只用 mock 服务验证协议层面往返，真实密钥场景
  建议 implement 阶段由用户用自己的密钥收尾验证一次。

## 六、`commands.rs` 改动

`AppState.pi_bridge: PiBridge` → `AppState.brain_bridge: BrainBridge`。
`send_chat_message` 的调用形态基本不变（`send_prompt` 换成接收 `Vec<ChatMessage>` 而不是
单个 `&str`，因为记忆子系统需要传历史上下文——这个接口形态提前对齐 `07-16-memory-subsystem-mvp`
的需求，避免这次接口设计完下次又要改）。

```rust
pub async fn send_prompt(&self, messages: &[ChatMessage]) -> Result<mpsc::Receiver<RpcEvent>>;
```

`ChatMessage` 结构本任务先定义最小版本（role + text），供 memory 子系统后续扩展
（如加 timestamp、token 估算等）。

## 七、设置面板（最简版，本任务范围内）

不追求完整 UI，只需要：baseUrl 输入框、apiKey 输入框（写入即走「四、」候选A流程）、
model 名称输入框（纯字符串，不做枚举下拉——型号会变，不锁定）、一个"保存"按钮触发
`configure`/respawn。Provider 种类（openai-compatible / anthropic 等）本任务可以先用一个
简单下拉或纯字符串，取决于候选1验证后 SDK 实际要求的形态。

## 八、兼容性与回滚

- 本任务完成后 `pi_bridge` 整体删除，不保留双轨。理由：Pi 时代的 GLM custom-provider
  extension（`enable_tools=false` 绕过网关不支持 tools 的问题）是专为 Pi 踩的坑，
  换了网关这个问题域也变了，没有"保留旧路径当 fallback"的价值，反而增加维护面。
- 回滚点：若候选1和候选2都在 spike 阶段严重受阻（不太可能，OpenAI 协议方言是行业事实标准），
  回退到"临时保留 Pi 作为过渡"由用户和我再议，不在本设计预设。

## 九、开放问题（留给 implement 阶段或 spike 结果决定）

- Windows Credential Manager 的 Rust 绑定（`keyring` crate 候选）在本机环境下的实际可用性
  —— spike 需要验证，若不可用启用候选B兜底。
- respawn 的实际耗时数字（预期 <100ms 级，但 Node 进程冷启动 + 网络握手可能更慢，需要实测）。
- provider 种类是否需要做成受限枚举，还是保持自由字符串——取决于候选1的 SDK 实际要求。
