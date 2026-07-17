# AIHelper

AIHelper 是一个基于 **Tauri 2 + Rust + React** 的 Windows 桌面陪伴助手。

当前主线已经具备文字聊天、活动窗口感知、截图变化检测、对话持久化和 Companion 主动反应。Live2D 与语音目前仍处于导入器/接口骨架阶段，不要把占位 UI 当成已完成能力。

## 当前能力

| 能力 | 状态 |
|---|---|
| OpenAI-compatible 流式聊天 | 已接通 |
| Brain 设置与 API Key 安全存储 | 已接通 |
| SQLite 对话历史与重启恢复 | 已接通 |
| 热窗口与滚动摘要 | 已接通 |
| 活动窗口感知、隐私过滤、截图变化检测 | 已接通 |
| Companion 冷却/概率主动反应 | 已接通 |
| Live2D model3.json 扫描与校验 | 已完成地基，尚未渲染 |
| VAD/STT/TTS | 仅 Trait + Stub |
| 安装包内置 Brain 网关 | 待实现，当前发布阻塞 |

## 架构概览

```text
React UI
  ├─ invoke / ipc::Channel ──> Tauri commands
  └─ Tauri events <────────── Rust UI bridges
                                  │
Rust application core
  ├─ EventBus                  tokio broadcast
  ├─ BrainBridge               JSONL 子进程桥接
  ├─ Perception                Win32 + xcap + aHash
  ├─ Memory                    SQLite + 热窗口 + 摘要
  ├─ CompanionReactor          冷却/概率/persona
  ├─ Live2D importer           model3.json 校验
  └─ Voice scaffold            VAD/STT/TTS 接口
                                  │
                 Node gateway.mjs ──> OpenAI-compatible LLM
```

详细说明见：

- `docs/architecture.md`
- `docs/architecture-brain.md`
- `docs/architecture-memory.md`
- `docs/architecture-voice.md`
- `docs/architecture-reliability.md`
- `docs/roadmap.md`

## 开发环境

当前主要目标平台是 Windows。

需要安装：

- Node.js
- pnpm
- Rust stable + Windows MSVC toolchain
- Tauri 2 所需 Windows 开发组件

安装前端与 Brain 网关依赖：

```powershell
pnpm install
npm ci --prefix src-tauri/src/brain_bridge/gateway
```

启动开发环境：

```powershell
pnpm tauri dev
```

## Brain 配置

推荐在应用的“设置”面板中填写：

- Base URL
- Model
- Provider：当前只实现 `openai-compatible`
- API Key

非敏感配置保存到：

```text
%APPDATA%/aihelper/brain-config.json
```

API Key 保存到 Windows Credential Manager，不写入配置文件。

开发时也可以使用环境变量：

```powershell
$env:BRAIN_BASE_URL = "https://example.com/v1"
$env:BRAIN_MODEL = "model-name"
$env:BRAIN_PROVIDER = "openai-compatible"
$env:BRAIN_API_KEY = "your-key"
pnpm tauri dev
```

本地无鉴权端点可以不设置 API Key。

## 质量检查

```powershell
pnpm build
cd src-tauri
cargo test --lib
cargo clippy --lib -- -D warnings
```

截至 2026-07-17：

- 前端生产构建通过
- Rust 默认测试：100 passed / 12 ignored
- 严格 Clippy：通过

Ignored 测试包含真实 Credential Manager、Win32、截图和 Brain 网关集成路径，需要在受控环境中手动运行。

## 数据与隐私

- 对话历史存储在 `%APPDATA%/aihelper/conversation.db`。
- SQLite 当前未加密。
- 敏感窗口命中黑名单后不会截图，标题和路径会被清空。
- 截图只在 Rust 内存中用于变化检测，目前不会发送给视觉模型。
- 用户输入、摘要请求和 Companion prompt 会发送到用户配置的 LLM 端点。

## 当前发布限制

当前版本是**开发环境可演示 MVP**，还不是可直接分发的安装包：

- `BrainBridge` 仍通过系统 `node` 启动开发目录中的 `gateway.mjs`。
- `tauri.conf.json` 尚未配置 Brain 网关 sidecar。
- 安装包尚未在未安装 Node.js 的干净 Windows 环境验收。
- 暂无 CI、前端自动化测试和安装包 smoke test。

下一项工作不是继续堆 UI，而是完成 `docs/roadmap.md` 中的 **P0 发布基线**。
