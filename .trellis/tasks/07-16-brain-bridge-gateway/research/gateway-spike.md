# Research：brain_bridge 技术选型 spike（AI SDK 多供应商网关验证）

> 状态：**已完成核心验证**。所有数字/包名/API 用法均为本机实测结果，非文档摘抄。
> 复现方式见文末「六、如何复现」。

## 一、验证目标（对应 implement.md 阶段0）

1. 云端一个供应商（带鉴权，模拟反代网关）流式对话跑通
2. 本地一个 OpenAI 兼容端点（无鉴权，模拟 llama.cpp/Ollama 形态）流式对话跑通
3. 验证"切换 provider/model 只改配置，不改代码"
4. （追加）验证错误处理路径是否符合 `architecture-reliability.md` 2.1a 的"失败要有明确反馈"

## 二、结论：候选1（Vercel AI SDK）验证通过，可以进入 design.md 定型

**实际安装版本**（`npm install` 实测锁定，注意 —— 请求 `^4`/`^0.1.0` 时 npm 实际解析到的版本）：
- `ai@4.3.19`
- `@ai-sdk/openai-compatible@0.1.17`

**核心 API**（README 记载 + 实测验证均一致）：
```ts
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

const provider = createOpenAICompatible({
  baseURL: "http://.../v1",  // 换供应商只改这个字段
  name: "随便起的标识",
  apiKey: "...",              // 本地端点可不传
});

const result = streamText({
  model: provider.chatModel("模型名字符串"),  // 换模型只改这个字段
  messages: [{ role: "user", content: "..." }],
  onError: (event) => { /* 见下方三、必须用这个，不能只用 textStream */ },
});

for await (const part of result.fullStream) { ... }  // 见下方三、
```

## 三、⚠️ 关键发现（本次 spike 最有价值的部分，会直接写进 design.md）

**`streamText()` 返回的 `textStream` 在请求失败时会静默结束，不抛错、不报任何信息**——
实测：故意用错误 API key 打云端 mock（服务端正确返回 HTTP 401），用 `for await (const delta
of result.textStream)` 消费，循环直接 0 次迭代结束，**外层 try/catch 完全捕获不到任何异常**，
`await result.finishReason` 等属性访问也未按预期反映错误状态。这如果被忽略，会导致
`architecture-reliability.md` 2.1a 明确要求的"鉴权失败必须给用户明确反馈"直接失效——
用户只会看到"助手不说话了"，和网络正常但恰好没有回复完全无法区分。

**正确用法**：必须用 `fullStream`（而非 `textStream`）配合 `onError` 回调：
```ts
const result = streamText({
  model: ...,
  messages: ...,
  onError: (event) => { /* event.error 是 AISDKError 子类实例 */ },
});
for await (const part of result.fullStream) {
  if (part.type === "error") {
    // part.error 是 APICallError 实例，带 statusCode / isRetryable 等字段
  }
}
```

实测故意错误密钥打云端 mock 的结果：
```
errorType: APICallError
message: unauthorized
statusCode: 401
isRetryable: false
```

`APICallError` 自带 `statusCode` 和 `isRetryable`，正好可以直接映射到
`architecture-reliability.md` 2.1a 的故障分类表（网络不可达/超时/限流429/鉴权401,403/
服务商中断）——**这个错误类型的字段设计本身就替我们省了一层"自己分类 HTTP 状态码"的工作**，
brain_bridge 的错误处理直接读 `APICallError.statusCode` 分支即可。

**对 implement.md 阶段1（Node 网关脚本）的直接影响**：网关脚本内部消费 `streamText` 结果时，
必须用 `fullStream` 而不是 `textStream`，`error` 类型的 part 要映射成协议里的
`{"type":"error","message":...}` 消息，绝不能用 `textStream` 图省事，否则会复现"鉴权失败
静默吞掉"这个真实踩过的坑。

## 四、验证记录：三个场景全部实测通过

### 场景1：云端反代形态（带 Bearer 鉴权，流式）
- Mock 服务：`mock-cloud.mjs`，监听 `127.0.0.1:4001`，要求 `Authorization: Bearer
  cloud-fake-key-123`，SSE 流式返回 `chat.completion.chunk`。
- 结果：`streamText` 成功流式收到全部 delta，拼接结果 `"你好，我是云端 mock。"`——
  完整往返，逐字流式输出验证通过。

### 场景2：本地端点形态（无鉴权，流式）
- Mock 服务：`mock-local.mjs`，监听 `127.0.0.1:4002`，不校验任何鉴权头。
- 结果：同一份 `runOnce()` 调用代码（零改动），只换了 `baseURL`/`apiKey`（改成
  `undefined`）/`model` 三个配置字段，成功流式收到 `"我是本地 mock模型。"`。
- **这正是要验证的核心诉求**："切换 provider 是配置变更，不是代码改动"——本次验证里
  两个场景用的是完全同一份 `runOnce()` 函数体，没有 if/else 分支判断"这是云端还是本地"。

### 场景3（追加）：鉴权失败的错误路径
见上方「三、」，`fullStream` + `onError` 正确捕获 401，`textStream` 会静默吞掉。

## 五、对 design.md 「五、技术选型」的回填

- **候选1（Vercel AI SDK 生态）：验证通过，采纳为 brain_bridge 网关脚本的实现基础。**
- 确定使用的包：`@ai-sdk/openai-compatible`（覆盖"讲 OpenAI 方言"的云端反代 + 本地
  llama.cpp/Ollama/vLLM/LM Studio 场景，这是用户当前明确的使用形态）。
- 版本锁定建议：`ai@4.3.19` + `@ai-sdk/openai-compatible@0.1.17`（本次实测版本，
  implement 阶段落地时可以看当时的 latest 版本决定是否跟进，但至少这个组合是验证过可用的）。
- 未验证的部分（超出本次 spike 范围，留待 implement 阶段或后续按需验证）：
  - 非 OpenAI 协议方言的供应商（如 Anthropic 原生 Messages API）是否需要引入
    `@ai-sdk/anthropic` 等额外包——本次 spike 只验证了 openai-compatible 这一条路径，
    因为用户明确的使用场景（CPA 反代 + 本地推理服务）都是 OpenAI 方言。若未来要接
    Anthropic 原生协议，需要补一次针对性验证。
  - 真实云端服务（如真实 GLM 网关）未在本次验证覆盖，因为不应该把真实 API key 交给
    自动化流程处理；协议层面 mock 服务已经充分验证 OpenAI 兼容协议的往返，真实密钥的
    验证建议由用户在 implement 阶段用自己的密钥手动跑一次 `test-gateway.ps1` 类似的
    脚本收尾确认。
  - `configure` 热更新消息（对应 design.md 四、）本次 spike 未覆盖，因为这是 brain_bridge
    自己的协议设计，不依赖 AI SDK 本身的能力——`createOpenAICompatible` 本身是无状态的
    工厂函数，"热切换"只需要在 Node 网关脚本内部重新调用一次工厂函数即可，不需要 AI SDK
    提供额外支持。

## 六、如何复现

```powershell
cd .trellis/tasks/07-16-brain-bridge-gateway/research/spike-pkg
npm install
# 终端1
node mock-cloud.mjs
# 终端2
node mock-local.mjs
# 终端3：核心验证（云端+本地切换）
node spike.mjs
# 终端3：错误路径验证（textStream 静默吞错 vs fullStream 正确捕获）
node spike-auth-fail.mjs      # 会看到 "FAIL" —— 这是预期的，证明 textStream 确实吞错
node spike-auth-fail-v3.mjs   # 会看到 "OK" —— 证明 fullStream+onError 是正确用法
node spike-fullstream-fields.mjs  # 验证成功路径 part.textDelta 字段名真实存在
```

## 八、补充验证：成功路径下 fullStream 的 part 类型序列（供 gateway.mjs 实现参照）

用 `spike-fullstream-fields.mjs` 实测（云端 mock，正常密钥），完整 part 类型序列：
```
step-start → text-delta ×N → step-finish → finish
```
确认 `part.textDelta`（注意不是 `part.text` 或 `part.delta`）是文本增量的真实字段名，
`gateway.mjs` 里 `if (part.type === "text-delta") { ... part.textDelta ... }` 的写法已按
此实测结果验证过，不是凭 TypeScript 类型定义猜的。`step-start`/`step-finish`/`finish`
三种类型网关脚本按"未知类型跳过"策略处理，不需要特殊响应。

## 十、正式实现（`src-tauri/src/brain_bridge/gateway/gateway.mjs`）协议往返验证

spike-pkg 只验证了 AI SDK 本身的能力；implement 阶段1 写完正式的 `gateway.mjs`（真实的
stdin/stdout JSONL 协议实现，非 spike 临时脚本）后，用同样的 mock 服务对**正式文件**
做了一遍完整协议往返验证，四个场景全部通过：

| 场景 | 输入 | 结果 |
|---|---|---|
| 云端反代（带鉴权，流式） | `configure`+`prompt` | `configured` → 9× `delta` → `end`，完整无截断 |
| 本地端点（无鉴权，流式） | `configure`+`prompt` | `configured` → 8× `delta` → `end`，完整无截断 |
| 未配置 baseUrl 就发 prompt | 只发 `prompt`，不先 `configure` | `error`（message 明确）→ `end`，不静默不卡死 |
| 未知 provider | `configure` 传 `provider:"anthropic-native"` | `configured`（配置本身先接受）→ 下一个 `prompt` 触发 `error`（拒绝执行，不静默 fallback） |

**过程中发现并修复一个真实 bug**：`gateway.mjs` 最初实现里，`process.stdin.on("end", ...)`
收到 EOF 立刻 `process.exit(0)`，但 `prompt` 消息是异步处理的（走 `processing` 这条 promise
链）——手动 `echo ... | node gateway.mjs` 这种"一次性发完立刻关闭 stdin"的调用方式下，
会导致进程在 `prompt` 还没处理完（甚至还没开始）时就退出，`delta`/`end` 全部丢失，
只留下 `configured`。**修复**：`stdin.on("end")` 改为等 `processing` 链 `finally` 后再
`exit`，保证收到 EOF 时若有 pending 的 prompt 处理，会等它跑完再退出。真实 Rust 部署场景
下 `ChildStdin` 常驻（只在 shutdown 时关闭），这个问题不会以同样方式触发，但脚本本身
对"提前收到 EOF"的输入保持健壮是必要的防御性修复，不能假设调用方永远不会提前关闭 stdin。

## 十一、文件清单（再更新）

- `spike-fullstream-fields.mjs` — 成功路径 fullStream part 类型/字段名验证
- 正式实现见 `src-tauri/src/brain_bridge/gateway/`（`package.json` + `gateway.mjs`），
  不在本 research 目录内，protocol 往返验证记录见上「十、」
