# 大脑通用接入：多供应商LLM网关+热更新+密钥安全

## 背景

承接父任务 `07-16-mvp-pivot-companion`。现状：`src-tauri/src/pi_bridge/` 驱动 Pi CLI 当聊天引擎，
`commands::send_chat_message` 硬绑定 `PiBridge`。Pi 身上真正有用的是"稳定驱动 JSONL RPC 子进程"
这层地基（lazy 启动、退避重启、JSONL 分帧、prompt 序列化——`.trellis/spec/backend/pi-rpc-protocol.md`
记录的坑都是这层的经验），不是 Pi 的编码 agent 身份。这次要换掉子进程里跑的东西，骨架继续用。

## Goal

做一个**协议无关**的通用 LLM 网关子进程（`brain_bridge`，替换 `pi_bridge`），满足：
- 不绑定单一 API 协议（不是"只支持 OpenAI 格式"），能接云端多家供应商 + 本地/反代端点，
  换供应商/换模型是配置变更，不是重新开发接入层。
- baseUrl/apiKey/model 三个字段可配置；非敏感字段（baseUrl/model/provider 种类）能热更新，
  不重启子进程；密钥变更允许子进程 respawn（用户无感），但**不允许**整个应用重启。
- 密钥安全：Rust 端不持久化密钥值、不写日志、不写配置文件明文；密钥经父进程环境继承给
  子进程（沿用 Pi 时代的"只做存在性检查，从不读值"模式），若要支持"设置面板里粘贴密钥"，
  必须明确一次性接触后立即转交系统安全存储（如 Windows Credential Manager）的边界，
  不能悄悄改成"Rust 内存长期持有明文密钥"。

## 范围边界（Non-Goals）

- 不做 Pi 的编码工具集等价物（bash/read/write/edit）——那部分明确不再是这个项目的职责。
- 不在本任务定型具体供应商/模型——用户会在云端/本地/反代之间频繁切换，接口层必须保持中立。
- 不在本任务实现记忆子系统的窗口/摘要逻辑（属于 `07-16-memory-subsystem-mvp`），本任务只需
  保证 brain_bridge 的请求接口能接收"已经拼好的上下文"（如 messages 数组），不关心这些消息
  从哪来。
- 语音快脑是否复用同一份 BrainConfig 是 `07-16-voice-pipeline-scaffold` 的开放问题，本任务
  只需保证 BrainConfig 的数据结构不排斥"多份独立配置同时存在"这种用法（比如聊天用一份、
  语音用另一份），不需要在本任务里实现语音那一侧。

## 技术选型：必须先 spike，不能凭空拍定

上一轮讨论提到 Vercel AI SDK（或等价的多供应商抽象库）作为候选，**但没有实测验证过**，
不能照搬到 design.md 当定论。技术选型环节要求：

1. 至少验证一条候选方案（Vercel AI SDK 或等价库）能否满足：
   - 云端一家供应商（如 OpenAI 兼容网关/反代）流式对话跑通
   - 本地一个 OpenAI 兼容端点（如 llama.cpp server / Ollama）流式对话跑通
   - 切换 provider/model 是配置项，不是代码改动
2. 验证产物按项目老规矩放 `research/`（参考 `.trellis/tasks/archive/2026-07/07-07-arch-review-hw-advice/research/`
   的先例），记录真实包名、版本号、踩坑点、协议解析细节——不是复述官方文档摘要。
3. 若首选方案 spike 失败或有致命限制，需要有 fallback 候选（如自己按 OpenAI 协议格式手写
   最小客户端 + 少数几个已知协议差异的适配层），design.md 阶段再定最终选型。
4. **本 PRD 和后续 design.md 中，涉及具体库名/包名/版本号的地方，spike 完成前只能写
   "候选，待验证"，不能写成既定事实。**

## Acceptance Criteria

- [ ] 有一份 `research/` 记录，包含至少一次真实跑通的多供应商切换验证（云端 + 本地/反代各一个）
- [ ] `brain_bridge` 子进程封装完成：lazy 启动、退避重启、JSONL（或等价）分帧、prompt 序列化
      （功能对等 `pi_bridge` 现有能力，协议细节可以不同）
- [ ] 支持 `configure` 类消息热更新 baseUrl/model/provider，不重启子进程即可生效
- [ ] 密钥变更触发子进程 respawn，全程不经过 Rust 读取密钥值（`env::var_os().is_none()` 存在性
      检查即可，参照 `pi-rpc-protocol.md` 第4节现有模式）
- [ ] `commands::send_chat_message`（或等价命令）改接 `brain_bridge`，端到端流式对话可用
- [ ] `pi_bridge/`、`pi-extensions/glm-provider.ts`、`spike/pi-glm/` 从代码库中移除
- [ ] 设置面板（哪怕最简版）可以让用户填 baseUrl/apiKey/model 并生效，不需要改代码/重新编译
- [ ] `.trellis/spec/backend/pi-rpc-protocol.md` 相关内容按新协议更新或替换（若新协议沿用 JSONL 分帧,
      更新文件名/内容；若协议完全不同，新增等价 spec 文档）
