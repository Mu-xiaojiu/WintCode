# MVP转型：砍代码手臂+通用大脑接入+companion化

## 背景

用户决定另起一个独立项目专做"写代码"能力（类似 LiveAgent/Codex 定位），AIHelper 不再兼任编码助手。
AIHelper 收窄为纯 companion 定位（类似 neuro-sama 效果）：常驻桌面、屏幕感知、闲聊吐槽、
未来接语音+Live2D，"一直陪着聊，不需要手动开新对话"。

`code_advisor` 模块从未落地（文档存在、代码不存在），`pi_bridge`（驱动 Pi CLI 当聊天引擎）是
MVP 过渡期临时方案，`architecture-brain.md` 早已定性"Pi 不该兼任大脑"。这次转型把这两笔债一次核销。

## Goal

把 AIHelper 从"Pi 代驾聊天 + 屏幕感知给代码建议"转型为"通用大脑驱动的常驻陪伴助手"：
- 聊天引擎从 Pi CLI 换成自研的通用多供应商 LLM 网关（brain_bridge），支持热更新配置、
  密钥不经 Rust 内存落地/落盘/落日志。
- 屏幕感知的消费端从"代码建议"改造为"companion 吐槽反应"。
- 打好记忆子系统 MVP 地基（分辨率衰减窗口 + 增量摘要 + 结构化事实 + SQLite 持久化），
  保证"一直续聊不失忆"这个核心体验在 Pi 隐式会话被移除后不倒退。
- 打好 Live2D 通用导入器和语音管线的地基（骨架/接口先行，具体形象/模型延后）。
- 同步重写受影响的架构文档。

## 范围边界（Non-Goals）

- 不做"完整编码 agent"能力（读写文件/跑命令/改代码）——这部分交给用户另起的项目。
- 不在本轮定型具体的云端/本地模型供应商——保持可配置，不锁定。
- 不在本轮做 Live2D 具体形象资源、也不做 Cubism Core 分发（版权/体积原因，用户自己去官网下）。
- 不在本轮做语音管线的完整可用实现（VAD/STT/TTS 真实接入延后），本轮只搭骨架+确认"语音快脑
  是否与聊天大脑共享同一份 BrainConfig"这个开放问题的接口形态。
- 记忆子系统本轮只做 MVP（滑窗+增量摘要+事实抽取+持久化骨架），不做长期向量检索的完整实现
  （sqlite-vec 检索可以是这个 MVP 的一部分，但检索质量调优、embedding 模型选型可以后续迭代）。

## 关键决策（本次对话已拍板，子任务设计阶段直接复用，不要重新讨论）

1. **大脑网关定位**：不是"只支持 OpenAI 协议格式"，是"通用多供应商 agent 网关"（类比 Vercel AI SDK
   的定位：一套接口屏蔽 OpenAI/Anthropic/Google/OpenAI-compatible 等家的 SDK 协议差异），
   避免以后遇到不支持某协议的模型还要重新开发接入层。
2. **进程形态**：复用 `pi_bridge` 现成骨架（lazy 启动、JSONL 分帧、退避重启、prompt 序列化）——
   这些是"稳定驱动 JSONL RPC 子进程"的通用地基，和 Pi 无关，改名 `brain_bridge` 继续用。
   子进程里跑的东西从 Pi CLI 换成自研的轻量 Node 网关脚本（技术选型见子任务 research spike）。
3. **热更新策略**：非敏感配置（baseUrl/model/provider 种类）走 RPC `configure` 消息热切，
   不重启子进程；密钥变更时自动 respawn 子进程（复用现成退避重启机制，用户无感，
   不是重启整个 App，是这个轻量 sidecar 自己重开一次）。
4. **密钥安全**：Rust 端只做存在性检查（`env::var_os().is_none()`），从不读值、不落配置、
   不进日志；密钥经父进程环境继承给子进程。若设置面板要支持"UI 里改密钥"（而非只认 OS 环境变量），
   设计阶段需要明确这条"一次性接触后立即转交系统安全存储"的边界，不能默认打破"从不摸值"。
5. **perception 骨架不用大改**：`Scene` 枚举本来就是通用场景分类，`window_tracker` /
   `screen_capture` / `change_detector` / `trigger` 四件套原样保留，只替换消费端
   （code_advisor → companion_reactor），且必须有冷却/概率闸门，不能每次切窗口都触发一条吐槽。
6. **记忆架构：分辨率衰减，不用"单阈值一把梭压缩"**（避免 Claude Code 式压缩悬崖）：
   - 热区：最近 K 轮原文硬保留，永不压缩。
   - 温区：滚动摘要，窗口每挤出一批旧对话就增量合并摘要（小批量高频次），不是攒到阈值才一次性总结。
   - 冷区：结构化事实条目（独立抽取，不经过摘要的有损滤镜），进检索库按需召回。
   - 摘要本身过长时才做"元压缩"（低频率）。
   - 原始轮次全部落 SQLite 持久化，永不物理删除；摘要/窗口只决定"这次默认塞给模型什么"，
     不代表原始内容消失，用户问起旧细节时可检索翻原文。
   - K/M 具体轮数、事实抽取是否用独立的（更便宜的）模型配置、元压缩触发时机——这些参数
     留给各子任务的 design.md 阶段实测校准，本 PRD 不预设数字。
7. **对话连续性**：应用内只有一个常驻 `ConversationSession`（不是"多会话线程随时新建"模型），
   跨重启需要持久化（用户已确认"持久化现在肯定要做"）。打字和未来的语音输入都写入同一个
   session，不因输入方式切换而分裂上下文。UI 不需要"新建对话"入口。

## 子任务清单

| 子任务 | 内容 |
|---|---|
| `07-16-brain-bridge-gateway` | 通用大脑网关：research spike（多供应商 SDK 技术选型）+ brain_bridge 实现 + 设置面板 + 密钥安全存储 + 删除 pi_bridge/pi-extensions/spike 全家桶 |
| `07-16-memory-subsystem-mvp` | 记忆子系统 MVP：ConversationSession + 分辨率衰减窗口 + 增量摘要 + 事实抽取 + SQLite 持久化 |
| `07-16-companion-reactor` | perception 消费端改造：code_advisor（文档幽灵）→ companion_reactor，人设 prompt + 冷却闸门 |
| `07-16-live2d-importer-foundation` | Live2D 通用导入器地基：model3.json 校验、manifest、占位形象、bring-your-own-core 说明 |
| `07-16-voice-pipeline-scaffold` | 语音管线脚手架：VAD/STT/TTS 骨架 + "语音快脑是否复用聊天用 BrainConfig"开放问题定案 |
| `07-16-docs-architecture-rewrite` | 文档同步：architecture.md 主文档改范围、architecture-brain.md 删 Pi 相关章节、architecture-reliability.md 删 Pi 无沙箱相关条目、architecture-memory.md 从"规划中"转正 |

## 依赖顺序（子任务间，供各自 implement.md 参考，不是本 PRD 的执行清单）

1. `brain-bridge-gateway` 是地基，其它子任务（尤其 `memory-subsystem-mvp`、`companion-reactor`）
   依赖它提供的聊天调用接口。建议最先做。
2. `memory-subsystem-mvp` 依赖 `brain-bridge-gateway`（需要往里塞窗口/摘要上下文）。
3. `companion-reactor` 依赖 `brain-bridge-gateway`（吐槽内容需要调用大脑）。
4. `live2d-importer-foundation` 独立性较强，可并行。
5. `voice-pipeline-scaffold` 是骨架先行，`voice` 与 `brain-bridge-gateway` 的 BrainConfig 接口
   形态需要对齐，建议在 `brain-bridge-gateway` 的 design.md 定型后再排。
6. `docs-architecture-rewrite` 建议放最后，等前面几项技术决策在各自 design.md 里落定，
   避免文档写完又要跟着改。

## Acceptance Criteria（父任务级，验证"转型完成"而非某个子任务）

- [x] `pi_bridge`、`pi-extensions/glm-provider.ts`、`spike/pi-glm/` 从代码库中移除
- [x] 聊天功能通过 `brain_bridge` 走通端到端（至少验证一个云端 provider + 一个本地/反代 provider）
- [x] 应用重启后，此前的对话历史仍可见/仍影响后续回复（持久化验证）
- [ ] 连续对话若干轮后（触发至少一次窗口滑出），回复仍能正确引用较早轮次提到的具体事实
      （验证"分辨率衰减"没有变成"一压就忘"）
- [x] 屏幕感知触发的吐槽有冷却/概率闸门，不会每次切窗口必发一条
- [x] `docs/architecture*.md` 不再出现"code_advisor 给代码建议"这个已废弃的定位描述
