# Companion Reactor 实施记录

## 阶段1：PRD + Design ✅

- 填充 PRD（从 TBD → 完整需求/AC）
- 编写 design.md（闸门设计、事件循环、人设 prompt、测试策略）

## 阶段2：reactor.rs — 闸门逻辑 ✅

创建 `src-tauri/src/companion_reactor/reactor.rs`：
- `CompanionReactorConfig`：cooldown_secs(60) / trigger_probability(0.3) / same_scene_probability(0.1)
- `CompanionReactor`：状态机（last_reaction + last_reaction_scene）
- `should_react(scene, roll) -> bool`：纯决策函数，三层闸门（冷却 → 选阈值 → 概率抽样）
- 8 个单元测试覆盖所有边界

**关键设计**：`roll` 外部传入 → 核心逻辑纯函数化 → 测试确定性验证无需 mock RNG。

## 阶段3：persona.rs — 人设 + 场景 ✅

创建 `src-tauri/src/companion_reactor/persona.rs`：
- `default_persona_prompt()`：内置 companion 人设（活泼/毒舌/简短/不给建议/中文）
- `scene_description(Scene) -> &str`：Coding→"写代码" 等中文映射
- `build_reaction_messages(process_name, scene) -> Vec<ChatMessage>`：system + user prompt
- 4 个单元测试

**修复**：persona prompt 中的半角引号 `"作为AI"` 导致 Rust 字符串提前终止 → 改用全角「」。

## 阶段4：mod.rs — 事件循环 + 前端载荷 ✅

创建 `src-tauri/src/companion_reactor/mod.rs`：
- `CompanionReactionPayload`：text + scene + timestamp（camelCase 对齐前端）
- `nano_roll(&mut seed) -> f64`：xorshift64 伪随机，不依赖 `rand` crate
- `init_seed() -> u64`：SystemTime 纳秒种子，保证非零
- `run_companion_reactor(app, bus, bridge, config)`：事件循环主体
  - 订阅 bus → 过滤 WindowFocused/ScreenPerceived → 跳过 blocked → 闸门决策 →
    send_prompt → 收集 Delta → emit companion-reaction
  - 失败静默 log warn + 跳过
- 4 个单元测试（roll 范围/变化性/seed/payload 序列化）

## 阶段5：接线 lib.rs ✅

修改 `src-tauri/src/lib.rs`：
- 新增 `mod companion_reactor;`
- `brain_bridge` 在 `.manage()` 时改为 `brain_bridge.clone()`（不消耗所有权）
- setup 闭包捕获 `brain_bridge_for_reactor = brain_bridge.clone()`
- `tauri::async_runtime::spawn(companion_reactor::run_companion_reactor(...))`
  与 perception bridge / screen-captured bridge 并列

## 阶段6：前端 types.ts + App.tsx + App.css ✅

修改 `src/types.ts`：
- 新增 `CompanionReaction` 接口（text + scene + timestamp）

修改 `src/App.tsx`：
- import `listen` from `@tauri-apps/api/event`
- import `CompanionReaction` type
- `reaction` state + `useEffect` 监听 `companion-reaction` 事件
- 8 秒自动淡出（setTimeout 清理）
- UI：黄色气泡 💬 + 反应文本，位于 PerceptionIndicator 和 chat-log 之间

修改 `src/App.css`：
- `.companion-reaction` 样式（暖黄色背景 #fff8e1，淡入动画）
- 暗色模式适配

## 阶段7：编译 + 测试 ✅

```
cargo build  → 0 errors, 6 warnings（全是既有的 unused imports/dead_code）
cargo test --lib → 79 passed, 0 failed, 12 ignored
npx tsc --noEmit → 0 errors
```

新增 16 个测试（reactor 8 + persona 4 + mod 4），测试总数 63 → 79。

## 阶段8：提交

- commit 1：代码（companion_reactor 模块 + lib.rs 接线 + 前端）
- commit 2：文档（PRD + design + implement）
