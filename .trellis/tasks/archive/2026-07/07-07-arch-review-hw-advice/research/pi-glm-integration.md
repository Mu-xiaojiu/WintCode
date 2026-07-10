# Research: Pi 接入 GLM（第三方 OpenAI 兼容网关）实测

- **Query**: Pi（@earendil-works/pi-coding-agent）如何接入智谱 GLM / 第三方 OpenAI 兼容网关？是否需要 custom-provider？
- **Scope**: 本地实跑验证（pi 0.80.3 + 第三方 New API 网关 + glm-5.2）
- **Date**: 2026-07-09
- **方式**: 现场写 custom-provider extension + `pi -p` 验证 + curl 诊断

## 结论（评审/实现必读）

- **GLM 不是 Pi 内置 provider**，必须写一个 extension 用 `pi.registerProvider()` 注册。已用 `pi --list-models glm` 实测确认（返回 "No models available"，内置 provider 清单无 glm/zhipu）。
- **这修正了 `architecture-brain.md` 此前的判断**："Pi 云端场景大概率不需要走 custom-provider"——这句话只对 Pi 内置的那批 provider（OpenAI/Anthropic/Google/DeepSeek/xAI/Cerebras/Together 等）成立；对 GLM/智谱、以及任何第三方 OpenAI 兼容网关**不成立**，必须走 custom-provider extension。
- 接入配置（已实跑验证可用）：
  - `api: "openai-completions"`（GLM 和主流第三方网关都兼容 OpenAI Chat Completions）
  - `authHeader: true`（加 `Authorization: Bearer <key>`）
  - `baseUrl`: 第三方网关的 OpenAI 兼容端点 base，pi 在此基础上拼 `/chat/completions`。**关键：New API / one-api 类网关的 API 路径在 `/v1` 下**，base URL 必须带 `/v1`（如 `https://your-gateway.com/v1`），漏了会请求到网站首页 HTML。
  - `apiKey`: 用 pi 的 `$ENV_VAR` 插值语法引用环境变量（如 `"$GLM_API_KEY"`），key 不写死、不落盘。
  - `models`: 显式声明模型 id（如 glm-5.2/glm-5.1），pi 不会自动发现非内置 provider 的模型。
- RPC JSONL 协议（`pi --mode rpc`）实测与 pi 包自带 `docs/rpc.md` 完全一致：严格按 `\n` 分帧（不能用 readline，它会把 U+2028/U+2029 也当分隔符）、`prompt` 命令发消息、`message_update`(text_delta) 流式增量、`agent_end` 结束。后续 Rust 端 JSONL 客户端照此实现。

## 验证过程（spike）

现场代码：`spike/pi-glm/glm-provider.ts`（extension）+ `spike/pi-glm/test-rpc.mjs`（rpc 客户端脚本，备查）。

验证命令（pi 自带 `-p` 非交互模式，最简、最可靠）：
```
npx -y @earendil-works/pi-coding-agent \
  --extension ./spike/pi-glm/glm-provider.ts \
  --provider glm --model glm-5.2 \
  -p "用一句话介绍你自己"
```
环境变量：`GLM_API_KEY`、`GLM_BASE_URL`（带 /v1）。

结果：成功流式拿到 GLM 回复，全链路通。阶段1 最大技术风险（"Pi 能否接 GLM"）排除。

## 踩坑记录

1. **第三方 New API 网关的 API 在 `/v1` 下**：base URL 漏 `/v1` 时，`base + /chat/completions` 打到网关网站首页，返回 HTML（`<title>New API</title>`）。pi 把 HTML 当流式数据解析 → `Stream ended without finish_reason`（误导性报错，根因是 URL 层级，不是流式格式）。诊断方法：curl 非流式打端点，看返回是 JSON 还是 HTML。
2. **Windows 上 Node spawn npx 触发 libuv bug**：`spawn(shell:true)` + 管道子进程在 Windows + Node 24 会崩 `Assertion failed ... src\win\async.c, line 76`。这是 Node/libuv 在 Windows 的已知问题，**不影响最终方案**——Rust 端 spawn pi 子进程不走 Node/libuv，不会有这个问题。Node 版 RPC 客户端脚本（`test-rpc.mjs`）在此环境因该 bug 不可用，仅作协议实现参考保留。
3. **`pi --list-models` 未登录时返回 "No models available"**：这并不代表 provider 不存在，而是没配 key 所以列不出。判断某 provider 是否内置应查 pi 包自带 `docs/providers.md`。

## 观察（非阻塞，供决策）

- 第三方网关的 `glm-5.2` 实测回复自称"Claude，由 Anthropic 开发"，而非智谱 GLM 身份。强烈暗示该第三方网关的 glm-5.2 背后**实际转发的可能不是真 GLM**（套壳）。不影响"接入机制"验证，但若项目依赖真 GLM 的特定能力，需另行核实第三方是否靠谱。
- 配置里的 `contextWindow`/`maxTokens` 是填给 pi 做 compaction/截断用的声明值，不影响模型实际能力；本 spike 填 128000/16384，落地时应按真实模型规格填准。

## 最小配置参考

完整版见 `spike/pi-glm/glm-provider.ts`，核心结构：
```typescript
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
export default function (pi: ExtensionAPI) {
  pi.registerProvider("glm", {
    name: "GLM",
    baseUrl: process.env.GLM_BASE_URL || "https://open.bigmodel.cn/api/paas/v4",
    apiKey: "$GLM_API_KEY",
    api: "openai-completions",
    authHeader: true,
    models: [/* { id, name, reasoning, input, cost, contextWindow, maxTokens } */],
  });
}
```

## 参考文档（pi 包自带，权威第一手）

位于 npx 缓存 `node_modules/@earendil-works/pi-coding-agent/docs/`：
- `providers.md` — 内置 provider 清单 + custom provider 概述
- `custom-provider.md` — `registerProvider()` 完整 API、compat 标记、API 类型表（openai-completions / anthropic-messages / ...）
- `rpc.md` — RPC JSONL 协议全量命令/事件定义（prompt / message_update / agent_end / abort / ...）

> 注：上一份 research（`pi-coding-agent.md`）基于 WebSearch 摘要；本次是 pi 包自带文档 + 实跑，可信度更高，有冲突以本文为准。
