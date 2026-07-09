# Research: `@earendil-works/pi-coding-agent`（架构文档中的 "Pi"）定位与能力

- **Query**: 架构文档把 Pi 通过 RPC 模式当作整个应用的"AI 引擎/大脑"驱动对话、屏幕理解、代码建议，这个定位是否成立？
- **Scope**: external（WebSearch + 尝试 WebFetch；本环境对 `registry.npmjs.org`/`github.com` 的直接 WebFetch 被网络策略拦截，结论主要基于 WebSearch 返回的页面摘要，见 Caveats）
- **Date**: 2026-07-07（含第一轮调研 + 本次补充复核）

## Findings

### 1. 它是什么
- **确认真实存在**，不是占位/虚构名称。`@earendil-works/pi-coding-agent` 对应 GitHub 仓库 `earendil-works/pi`（官网 `pi.dev`）。仓库自述为 "AI agent toolkit: unified LLM API, agent loop, TUI, coding agent CLI"——项目本体是一个**通用 agent 工具包**（`@earendil-works/pi-ai` = 统一多 provider LLM API；`@earendil-works/pi-agent-core` = agent 运行时），`pi-coding-agent` 是构建在这个通用工具包之上的**具体产品：终端编码 agent CLI**，定位与 Claude Code / GitHub Copilot CLI / Codex CLI 属同一类别。
- 项目非常活跃：GitHub star 数从 2026 年 5 月一篇报道的 46,000+ 涨到近期快照的约 65,800（fork 8,000）乃至约 67,300（fork 8,300）——快速增长的热门开源项目，并非小众/无人问津的包。npm 上能查到独立页面，版本号在 0.7x（活跃发布中，未到 1.0）。
- 默认工具集只有四个：**read / write / edit / bash**（加内建 grep/find/ls），核心设计目标就是"读写编辑文件 + 跑 shell 命令"，面向"改代码"。可通过 TypeScript Extensions 扩展工具/斜杠命令/事件钩子/自定义 UI。
- 设计上刻意不内置 sub-agents、plan mode 等功能，鼓励通过扩展自行搭建——进一步印证"核心极简、靠扩展变通用"的思路。有旁证：其底层 agent 栈（pi-agent-core/pi-ai）被至少一个其他项目（"OpenClaw"）复用做别的 agent 产品，说明底层框架具备跨场景通用性，但 `pi-coding-agent` 这个具体包仍是"编码"取向。
- 来源：[GitHub - earendil-works/pi](https://github.com/earendil-works/pi)、[Pi Coding Agent 官网](https://pi.dev/)、[npm - @earendil-works/pi-coding-agent](https://www.npmjs.com/package/@earendil-works/pi-coding-agent)、[Pi: The Open-Source AI Coding Agent You Probably Haven't Tried Yet (DEV Community)](https://dev.to/arshtechpro/pi-the-open-source-ai-coding-agent-you-probably-havent-tried-yet-2h0h)、[Pi: A Coding Agent Harness You Can Reshape Around Your Workflow (silenceper.com)](https://silenceper.com/en/article/2026-05-27-pi-coding-agent-harness/)

### 2. RPC 模式协议（`pi --mode rpc`）
- **官方有专门文档**：`https://pi.dev/docs/latest/rpc`，及仓库内 `packages/coding-agent/docs/rpc.md`。协议比架构文档假设的更具体：
  - 严格 JSONL：只用 `\n`（LF）做记录分隔符（官方特别提醒 Node 的 `readline` 因为也会按 U+2028/U+2029 分割，并不完全协议兼容，非 Node 客户端要自己按 `\n` 切——这一点 Rust 客户端实现要注意）。
  - 所有命令支持可选 `id` 字段做请求/响应关联。
  - 示例：客户端发 `{"type": "prompt", "message": "Hello!"}`，代理端通过事件流返回 `message_update`（assistant 消息增量）、`agent_end`（本轮结束）等事件。
  - 有一套叠加在基础协议上的 **Extension UI 子协议**：扩展可通过 `ctx.ui.select()/confirm()/input()/editor()` 发起交互，RPC 模式下转化为 `extension_ui_request`（stdout）/`extension_ui_response`（stdin，需带同一 `id`）的请求-响应对；`notify/setStatus/setWidget/setTitle` 等是 fire-and-forget，不需要回应。
  - 官方建议：纯 Node.js 集成直接用 SDK（`AgentSession`，见 `src/core/agent-session.ts`），非 Node 场景才用 `pi --mode rpc` 走 stdin/stdout JSONL——这与架构文档"Rust 端做 JSONL 客户端"的判断完全吻合。
- 结论：架构文档对"RPC 模式为跨语言/子进程集成设计"的判断**准确**，且协议是公开、有字段定义的，接入前应通读 `rpc.md` 全文。
- 来源：[RPC Mode · Docs · Pi](https://pi.dev/docs/latest/rpc)、[pi/packages/coding-agent/docs/rpc.md (GitHub)](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc.md)

### 3. 是否支持本地/自建 OpenAI 兼容或 Anthropic 兼容端点
- **确认支持，且有官方专门文档**：`https://pi.dev/docs/latest/custom-provider`（仓库内 `packages/coding-agent/docs/custom-provider.md`）。关键机制：
  - 可通过 Extension API 注册自定义 provider，指定 `baseUrl`、`apiKey`、api 类型（如 `"openai-completions"`）和模型元数据；也可以只覆盖已有 provider 的 `baseUrl`/headers（不提供 models 时沿用原模型列表指向新端点）。
  - 官方明确支持**动态发现本地模型**：可写一个 extension，启动时异步请求本地服务的模型列表接口（示例是 `http://localhost:1234/v1/models`，LM Studio 默认端口），把结果注册为可用模型，能出现在 `pi --list-models` 里。
  - 更底层的 `@earendil-works/pi-ai` 库会基于 `baseUrl` 自动识别一批已知 OpenAI 兼容 provider（Cerebras/xAI/DeepSeek/Together AI 等），自定义/未知端点可用 `compat` 字段手动指定；官方原话："any OpenAI-compatible API such as Ollama, vLLM, or LM Studio is supported"。
  - 最简单的直接配置方式：定义一个 `api: "openai-completions"` 的 Model 对象，`baseUrl` 指向 `http://localhost:11434/v1`（Ollama 默认端口）即可跑起来。
- **结论（本次评审最关键的问题之一，答案是肯定的）**：Pi 架构上就是"多 provider、baseUrl 可配置"的，本地 llama.cpp/Ollama/vLLM/LM Studio 起的 OpenAI 兼容服务可以直接接入，不需要改 Pi 本身代码。"把 Pi 保留为代码开发模块、同时指向本地大模型而非云端 API"这条路径**技术上可行**。
- 来源：[Custom Provider · Docs · Pi](https://pi.dev/docs/latest/custom-provider)、[pi/packages/coding-agent/docs/custom-provider.md (GitHub)](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/custom-provider.md)、[pi/packages/ai/README.md (GitHub)](https://github.com/earendil-works/pi/blob/main/packages/ai/README.md)

### 4. 是否支持多模态（截图/图片）输入
- **支持，但强依赖所选模型本身是否为多模态模型**，不是无条件"喂图就能看懂"：
  - CLI 层可直接 `pi -p @screenshot.png "What's in this image?"` 带图调用。
  - SDK 层 `session.prompt()` 的 `PromptOptions` 有原生 `images: ImageContent[]` 字段（`agent-session.ts:174`），架构文档设想的 `sendUserMessage(prompt + 图像)` 这种用法在 API 设计上成立。
  - **关键限制**：若当前模型本身不支持图片输入（例如接入的本地纯文本模型），Pi 不会自动"看懂"图片。社区有配套扩展包 `@smoose/pi-vision`：模型不支持图片时自动挂载 `image_vision` 工具，把图片理解委托给另一个多模态模型/CLI，转成文字描述再喂给主模型；切回多模态模型后该工具自动消失。
  - 存在真实的粗糙边缘：GitHub issue #3022（`gemma4:31b-cloud` 多模态模型"看不见"图片）反映"图片作为工具调用结果返回"这条路径不同 provider 支持不一致，官方在讨论加 `supportsMultimodalToolResults` 兼容标记；issue #3318 讨论"图片直接作为原生 content block 传给模型"的理想架构尚未完全打通。
  - 有实测案例：一篇 2026 年 macOS 本地 coding agent 搭建博客提到，本地模型要先用 llama.cpp 的 `--mmproj` 加载多模态投影层，llama.cpp 自己先"声明"支持多模态，Pi 才能真正把图片传过去。
- **结论**：架构文档"用 Pi 分析屏幕截图给建议"在协议层面可行，但要求接入的模型（云端或本地）本身具备视觉理解能力，且社区反馈显示这条路径仍有兼容性 rough edge，不是"插上就完美工作"的成熟度，需预留联调时间。
- 来源：[earendil-works/pi issue #3022](https://github.com/earendil-works/pi/issues/3022)、[earendil-works/pi issue #3318](https://github.com/earendil-works/pi/issues/3318)、[How to Setup a Local Coding Agent on macOS (ikyle.me)](https://ikyle.me/blog/2026/how-to-setup-a-local-coding-agent-on-macos)、[pi.dev/packages/@smoose/pi-vision](https://pi.dev/packages/@smoose/pi-vision)

### 5. 安全边界（补充发现，与 PRD"足部：异常处理/安全检测"直接相关）
- 补充调研中发现一个原本 5 个问题之外、但对评审很重要的事实：**Pi 默认不内置权限系统**来限制文件系统/进程/网络/凭据访问——默认以"启动它的用户和进程的权限"运行；官方说法是需要更强边界要靠外部容器化/沙箱。
- 直接影响：如果按架构文档设想让 Pi 以"感知事件驱动、自动截图 + 自动调用 bash/write/edit"的方式无人值守运行（code_advisor 的设计），且没有额外权限代理层，理论上 prompt injection（截图内容、消息里混入的恶意指令）可能直接触发未经确认的文件写入/命令执行。这正好命中 PRD 里"足部：异常处理、安全检测、进程异常终止兜底"要补的那类风险，需要在 Rust 宿主进程侧做权限代理/沙箱/操作确认，不能假设 Pi 自己会兜底。
- 来源：同问题1的 [GitHub - earendil-works/pi](https://github.com/earendil-works/pi)（安全模型描述来自项目 README/概述部分）

## Caveats / Not Found

- **方法论限制**：本次核实中，对 `registry.npmjs.org`、`github.com` 的直接 WebFetch 请求被本环境网络安全策略拦截（返回"Unable to verify if domain is safe to fetch"），以上结论主要基于 WebSearch 返回的页面摘要/转述，**不是逐字读取官方原始页面得到的**。核心结论（RPC 协议字段、custom-provider 机制）在多个独立来源间高度一致，可信度较高，但正式接入前建议由人直接打开 `pi.dev/docs/latest/rpc`、`pi.dev/docs/latest/custom-provider`、`github.com/earendil-works/pi` 通读原文再定架构，不要仅凭本文档拍板。
- **GitHub star 数**存在快照差异（46k+ / 65.8k / 67.3k，对应不同时间点），说明项目增长快、数据也在变，本文数字仅作"热门活跃项目"的定性判断，不要当精确值引用。
- **`@mariozechner/pi-coding-agent` 更名为 `@earendil-works/pi-coding-agent`** 这条历史沿革信息来自第一轮调研，本轮未重新单独核实具体更名时间和功能是否完全平移，如果重要建议单独确认。
- **完整的 JSONL 事件/命令类型清单**没有列全（只确认了 `prompt`/`message_update`/`agent_end`/`extension_ui_request`/`extension_ui_response` 等若干个），需要权威完整列表应直接读 `rpc.md` 全文。
- 没有找到 Pi 在长对话/长上下文场景下是否有专门"记忆管理"机制的资料——这与 PRD"长对话不降智不丢上下文"的诉求相关，但属于另一份 research（`long-context-memory.md`）的范畴，本文未展开。

## 对评审的关键结论

补充核实之后，结论比"简单的定位不匹配"更细致：

1. Pi **底层是通用 agent 工具包**（统一多 provider LLM API + agent runtime + 可扩展工具系统），**上层 `pi-coding-agent` 产品默认形态是编码工具**（默认工具集 read/write/edit/bash，UX 和系统提示词偏向编码场景）。"把 Pi 改造成通用对话+任务分发大脑"技术上不是不可能（有 extension 机制、多 provider 架构、自定义工具），但**默认包不是为这个角色设计的**，做到位需要真正投入扩展开发工作，不是改几个配置参数就能变身。
2. 本地模型接入（问题3）和图片输入（问题4）这两个原本的"未知项"，现在都确认**协议层面支持**——对架构文档是好消息，技术路径是通的。但图片输入这条路的成熟度依赖具体本地模型的多模态能力，社区反馈显示还有兼容性 rough edge，不要预期零集成成本。
3. **新增风险**：Pi 默认没有权限/沙箱边界，如果架构文档打算让它在无人值守情况下响应屏幕感知事件并自动执行 bash/write/edit，需要在 Rust 宿主侧补一层权限代理/沙箱/操作确认机制——呼应 PRD 里"足部"设计缺失的评审意见，建议在评审结论里明确点出。
4. 综合建议仍然是：**让 Pi 专注"代码开发"这一个垂直角色**（这是它默认形态最擅长、社区验证最多的场景），"日常对话+任务分发的大脑"角色交给本地通用大模型（见 `hardware-model-landscape.md` 的模型推荐）单独实现更稳妥；"屏幕理解/翻译"这类感知类角色，可以由本地多模态模型或 Pi 分别承担，但无论选哪个，都要单独验证多模态兼容性和延迟，不能想当然。
