# Journal - Master (Part 1)

> AI development session journal
> Started: 2026-07-07

---



## Session 1: 语音快脑改回本地部署：架构文档级联更新

**Date**: 2026-07-08
**Task**: 语音快脑改回本地部署：架构文档级联更新

### Summary

延续 2026-07-07 会话的决策：语音快脑（语音手臂里负责生成对话文本的 LLM）确认改回本地部署、不走云端 API，理由是云端网络往返会威胁语音场景'接话感'的低延迟目标。上一会话已在 architecture-brain.md 顶部标注了这个决策但未级联到全文档，本次会话补齐了所有受影响文档的一致性修订。

### Main Changes

- **architecture-brain.md**：修复上一会话遗留的内部矛盾（顶部⚠️已说明语音走本地，但四、章节标题/4.1硬件影响/4.2表格/进程拓扑表格行仍是旧的"语音快脑云端"表述）；新增 4.1「显存调度」子节，核心结论是推荐**大脑与语音快脑共享同一个常驻 MoE 模型实例**（候选从 Qwen3-32B 稠密调整为 Qwen3-30B-A3B-Instruct-2507 / Qwen3.6-35B-A3B / gpt-oss-20b），深度任务按需切换到更大的稠密模型；4.2 表格移除语音快脑云端行，连锁影响收窄到视觉理解+Pi两个云端手臂。
- **architecture-voice.md**：全文改写，核心假设从"语音快脑云端"翻转为"语音快脑本地、与大脑共享显存"。延迟预算表恢复本地 LLM 数字；移除"云端语音快脑冲击"章节，新增"本地共享显存的真实考量"章节；「四、打断设计」「五、并发与优先级」重新定位为本地推理资源抢占问题（大脑和语音快脑现在很可能是同一个模型服务的两类请求，需要真正的请求级优先级调度，而不是简单的客户端取消云端请求）——这是本次改动引入的新工程问题，此前云端方案不存在。
- **architecture.md**：同步"完整蓝图与本文档的关系"对照表的语音连麦行、事件总线小节的部署归属说明。
- **architecture-reliability.md**：2.1a 云端故障类别从三个手臂收窄为 Pi/屏幕理解两个；2.1 补充大脑+语音共用本地模型服务后的重要性提升；2.2 显存监控范围扩大到语音，成本监控移除语音的云端计费项；2.5 数据出站边界改写为"两个云端手臂+一个本地例外"，语音对话默认不出本机；API key 存储收窄为两个接入点。
- **architecture-memory.md**：embedding 与对话模型的显存共存关系不再"完全可忽略"，需要和大脑/语音共享的 MoE 模型一起核算总占用；记忆检索与语音生成请求共享本地资源的调度问题指向 architecture-voice.md 五、。
- **.trellis/tasks/07-07-arch-review-hw-advice/prd.md**："手臂均为云端 API"改为"默认云端 API，语音快脑例外本地"，硬件约束范围从"只覆盖大脑"扩大到"大脑+语音快脑共享同一本地模型实例"。
- 所有改动均为文档修订，未涉及代码；所有候选模型型号仍标注为"当前参考，非用户已确认选型"，一个模型两用（大脑+语音）在真实并发场景下的延迟/质量表现尚未实测，是当前最大的未验证风险点。


### Git Commits

(No commits - planning session)

### Testing

- [OK] (Add test results)

### Status

[OK] **Completed**

### Next Steps

- None - task complete


## Session 2: 架构评审收尾 + GLM 接入实测

**Date**: 2026-07-10
**Task**: 架构评审收尾 + GLM 接入实测
**Branch**: `master`

### Summary

收尾 arch-review-hw-advice 评审任务。该任务产出已全部落到 docs/architecture*.md（v1.5/v1.6）并提交：架构评审结论 + 本地模型选型建议 + GLM custom-provider 接入实测。spike/pi-glm 验证了 pi --mode rpc 的 JSONL 协议（prompt→message_update(text_delta)→agent_end，按 \n 分帧）和 custom-provider extension（registerProvider, openai-completions, authHeader, baseUrl 带 /v1），排除了阶段1最大技术风险。本会话仅做收尾（归档 + journal），无新代码。

### Main Changes

(Add details)

### Git Commits

| Hash | Message |
|------|---------|
| `f1122d4` | (see git log) |

### Testing

- [OK] (Add test results)

### Status

[OK] **Completed**

### Next Steps

- None - task complete


## Session 3: 阶段1 事件总线 + Pi 桥接：Tauri↔Pi↔GLM 链路打通

**Date**: 2026-07-13
**Task**: 阶段1 事件总线 + Pi 桥接：Tauri↔Pi↔GLM 链路打通
**Branch**: `master`

### Summary

实现 event_bus.rs（broadcast 可丢 + ChatMessage 经 Tauri ipc::Channel 无损交付的可靠性分级）与 pi_bridge/（sidecar 生命周期：lazy 启动/指数退避重启/退出 kill 无孤儿；JSONL rpc_client 只按 \n 分帧；protocol 事件解析 + 模型错误冒泡不静默）+ commands.rs send_chat_message 流式 + 前端最小对话界面。离线 19 tests / clippy / build 全绿；#[ignore] live 测试对真 pi+GLM 实测通过。

关键发现（调试得来，已落 .trellis/spec/backend/pi-rpc-protocol.md）：
1) GLM 第三方网关（New API 类，usage_source=anthropic，疑似 Claude 套壳）处理不了 pi 默认带 tools 的 agent 请求 → 422 bad_response_status_code。最简请求（无 tools）正常。Phase 1 chat 用 pi 的 --no-tools（SidecarConfig.enable_tools=false）解决；将来代码开发手臂需 tools 时必须换支持 tool-calling 的 provider。
2) pi 把模型调用失败放在 message_end.message.stopReason=error + errorMessage 里——必须解析冒泡成 Error，否则用户只看到空回复（最初当未知事件跳过，422 被静默吞掉）。
3) JSONL 严格按 \n(0x0A) 分帧，绝不能用 readline（U+2028/2029 会被误切）——pi 包自带 rpc.md 明确写了，已落实 + 单测。
4) UI 流式是 token 级真流式（从左往右渐进出现证明逐条到达），但 GLM 启动有 ~2-3s（pi lazy 启动 + 模型 TTFT）+ 生成快视觉像 burst；首条消息的 pi 启动延迟未来可改预启动消除。

GLM_API_KEY 只做存在性检查、值经父进程 env 继承，绝不落盘/进日志。

### Main Changes

- Detailed change bullets were not supplied; see the summary above.

### Git Commits

| Hash | Message |
|------|---------|
| `28aaa49` | (see git log) |

### Testing

- Validation was not recorded for this session.

### Status

[OK] **Completed**

### Next Steps

- None - task complete


## Session 4: 阶段2a 屏幕感知：活动窗口检测（Win32 + hook）

**Date**: 2026-07-15
**Task**: 阶段2a 屏幕感知：活动窗口检测（Win32 + hook）
**Branch**: `master`

### Summary

实现 perception/ 模块：window_tracker（windows crate 调 Win32 拿标题/pid/exe 路径 + classify_scene 场景判别）、foreground_hook（SetWinEventHook 事件驱动——专用线程+PeekMessageW+thread_local 回调解决 extern fn 无捕获+HWND→isize 跨 channel+AtomicBool 干净 shutdown）、trigger 去抖、run_perception（消费 hook 流→去抖→黑名单 redact→publish WindowFocused，可注入 fetcher 便于单测）。事件总线加 WindowFocused 变体（可丢 broadcast，含 blocked）。commands 加 perception bridge（bus→perception-update，UI 安全载荷无 title/exe）+ set_perception_paused。前端 PerceptionIndicator。lib.rs 用 Arc<Mutex<Option<handle>>> slot 解决 hook 生命周期（setup 写入/Exit take-shutdown）。

两个 spike 先行验证（像阶段1 的 GLM spike）：拿窗口数据 + hook 链路，零意外。

关键发现/教训（已落 .trellis/spec/backend/win32-foreground-hook.md）：
1) windows crate v0.62 的 API 坑：HWND 是 *mut c_void 用 .0.is_null()（非 ==0）、PeekMessageW（无统一 PeekMessage）、EVENT_SYSTEM_FOREGROUND/WINEVENT_OUTOFCONTEXT 常量未导出要用字面量 0x3/0x0、hook 在 Win32_UI_Accessibility feature。
2) hook 线程模型：OUTOFCONTEXT 事件要安装线程跑消息循环；PeekMessage 抽队列时即触发回调（无需 GetMessage/DispatchMessage）；回调 extern system fn 无捕获→用 thread_local 存 Sender；HWND 非 Send→转 isize 跨 channel。
3) **pause 竞态**（live 调试发现）：perception-update 载荷带 paused + 前端 setPaused(p.paused) 会和按钮乐观翻转竞态——点按钮→应用获焦→hook 触发旧 paused 事件→覆盖。修复：paused 移出载荷，按钮本地维护（前端唯一 toggler 的状态别从事件流回灌）。
4) 隐私（reliability 2.5）：tracing 绝不打 title/exe、黑名单 redact、跨 IPC 最小暴露（只发 process_name/scene/blocked）。

40 tests/clippy/build 全绿；live 验证通过（Alt-Tab 跟随、暂停一次点击生效、关闭无孤儿）。截图/视觉验证由用户完成。

### Main Changes

- Detailed change bullets were not supplied; see the summary above.

### Git Commits

| Hash | Message |
|------|---------|
| `1a8a103` | (see git log) |

### Testing

- Validation was not recorded for this session.

### Status

[OK] **Completed**

### Next Steps

- None - task complete


## Session 5: 收尾杂项：trellis 工具提交 + 完成 bootstrap-guidelines

**Date**: 2026-07-15
**Task**: 收尾杂项：trellis 工具提交 + 完成 bootstrap-guidelines
**Branch**: `master`

### Summary

两件独立收尾：① 提交会话前 trellis update 带来的工具改动（0.6.5→0.6.6，hooks/scripts/workflow/skills，f7cc428），之前一直游离在工作树里。② 执行完 00-bootstrap-guidelines：填充全部 11 个占位 spec（backend: directory-structure/database(N/A yet)/error-handling/logging/quality；frontend: directory-structure/component/hook/state-management/type-safety/quality），全部基于阶段1-2 真实代码 + 文件引用 + 踩过的坑（pause 竞态、JSONL \n 分帧、隐私不打 title/exe、失败不静默），不写理想化。spec 索引标记 ✅ Filled，bootstrap 任务 finish+archive。现在 .trellis/spec/ 是真内容（含此前的 pi-rpc-protocol + win32-foreground-hook 两篇专题），后续 sub-agent 会按 jsonl manifest 自动加载这些约定。

### Main Changes

- Detailed change bullets were not supplied; see the summary above.

### Git Commits

| Hash | Message |
|------|---------|
| `f7cc428` | (see git log) |
| `148fe00` | (see git log) |

### Testing

- Validation was not recorded for this session.

### Status

[OK] **Completed**

### Next Steps

- None - task complete
