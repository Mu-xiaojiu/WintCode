# Companion Reactor 技术设计

## 一、模块结构

```
src-tauri/src/companion_reactor/
  mod.rs       — 模块门面 + 事件循环 run_companion_reactor() + CompanionReactionPayload + nano_roll
  reactor.rs   — CompanionReactor + CompanionReactorConfig + should_react() 闸门逻辑
  persona.rs   — default_persona_prompt() + scene_description() + build_reaction_messages()
```

## 二、闸门设计（核心：冷却 + 概率 + 同场景降权）

### CompanionReactor 状态机

```rust
pub struct CompanionReactor {
    config: CompanionReactorConfig,       // cooldown_secs, trigger_probability, same_scene_probability
    last_reaction: Option<Instant>,       // 上次反应时间（冷却计时基准）
    last_reaction_scene: Option<Scene>,   // 上次反应的场景（同场景降权判断）
}
```

### should_react(scene, roll) -> bool 决策流程

```
1. 冷却检查：last_reaction.elapsed() < cooldown_secs → return false
2. 选择概率阈值：
   - last_reaction_scene == Some(scene) → same_scene_probability（低）
   - 否则 → trigger_probability（正常）
3. 概率抽样：roll < threshold → 更新状态 + return true; 否则 return false
```

**关键设计决策**：
- `roll` 由调用方（事件循环）生成后传入，`should_react` 是纯决策函数——测试直接传 0.0/0.5/0.99
  确定性验证，不需要 mock RNG。
- 未触发时不更新 `last_reaction`（冷却计时器不动）——只有真正触发了才重置，避免
  "roll 没过但冷却计时器被刷新"的 bug。

### 默认参数

| 参数 | 默认值 | 含义 |
|------|--------|------|
| `cooldown_secs` | 60 | 两次反应最小间隔（秒） |
| `trigger_probability` | 0.3 | 通过冷却后的触发概率（场景变化时） |
| `same_scene_probability` | 0.1 | 同场景降权概率（避免一直吐槽同一场景） |

参数可在 design 阶段调优、在 lib.rs 装配时传入。MVP 用默认值。

## 三、事件循环（run_companion_reactor）

```
订阅 EventBus
  ↓
收到 WindowFocused 或 ScreenPerceived
  ↓
提取 (scene, process_name, blocked)
  ↓
blocked == true → 跳过（隐私边界）
  ↓
roll = nano_roll(&mut seed)    ← xorshift64，不依赖 rand crate
  ↓
reactor.should_react(scene, roll) == false → 跳过
  ↓
messages = build_reaction_messages(process_name, scene)  ← system prompt + user prompt
  ↓
bridge.send_prompt(&messages)  ← 共享 BrainBridge（prompt_lock 自动串行化）
  ↓
收集 Delta → 拼成完整文本
  ↓
app.emit("companion-reaction", CompanionReactionPayload { text, scene, timestamp })
```

**失败处理**：brain_bridge 错误、网关未配置、空回复 → 静默 log warn + 跳过，不影响应用运行。

## 四、与 brain_bridge 的并发关系

brain_bridge 内部有 `prompt_lock`（`OwnedMutexGuard`），保证同一时刻只有一轮 prompt 在进行。

- 用户正在聊天时 reactor 触发 → reactor 的 `send_prompt` 自动排队等待。
- 冷却闸门（默认 60s）保证 reactor 触发频率极低，实际争用概率很小。
- 即使 reactor 的请求被聊天阻塞，也只是延迟几秒，不影响正确性。

## 五、人设 Prompt

### System Prompt（default_persona_prompt）

内置默认人设：活泼、毒舌、略带傲娇的桌面陪伴角色。关键约束：
- 只说一两句话（防止 LLM 滔滔不绝刷屏）
- 不给建议、不教用户做事（companion 不是 assistant）
- 用中文回复

### User Prompt（build_reaction_messages）

根据 `process_name` 和 `scene` 构建：
```
（用户当前场景：写代码，正在使用 Code）请随口吐槽一句。
```
`process_name` 为空时省略"正在使用"部分。

## 六、前端交付

### Tauri 事件 `companion-reaction`

```typescript
interface CompanionReaction {
  text: string;    // LLM 生成的吐槽
  scene: Scene;    // 触发场景
  timestamp: number; // Unix 秒
}
```

### UI 展示

反应显示为一个黄色气泡（`companion-reaction` CSS class），位于感知指示器和聊天区域之间。
收到新反应后 8 秒自动淡出。有淡入动画。

## 七、随机数方案

不引入 `rand` crate——用 xorshift64 + `SystemTime` 纳秒种子。
`nano_roll(&mut seed) -> f64` 输出 [0.0, 1.0)，1000 次采样验证分布合理。

## 八、测试策略

### 单元测试（reactor.rs — 8 个）

| 测试 | 验证点 |
|------|--------|
| `first_reaction_triggers_when_roll_below_threshold` | 首次调用 roll < threshold 触发 |
| `first_reaction_skipped_when_roll_above_threshold` | 首次调用 roll ≥ threshold 不触发 |
| `cooldown_blocks_immediate_followup` | 冷却期内 roll=0.0 也被挡住 |
| `cooldown_recovers_after_expiry` | cooldown_secs=0 时不受冷却限制 |
| `same_scene_uses_lower_probability` | 同场景用 same_scene_probability |
| `different_scene_uses_normal_probability` | 不同场景用 trigger_probability |
| `failed_roll_does_not_reset_cooldown` | 未触发不重置冷却计时器 |
| `boundary_roll_equals_threshold_does_not_trigger` | roll == threshold 不触发（严格小于） |

### 单元测试（persona.rs — 4 个）

验证人设 prompt 非空、场景描述覆盖所有变体、prompt 构建包含正确信息。

### 单元测试（mod.rs — 4 个）

验证 nano_roll 范围/变化性、seed 非零、payload 序列化 camelCase。

### E2E（延后）

reactor 的完整事件循环（bus → 闸门 → brain_bridge → emit）需要真实 Tauri AppHandle
和 mock 服务，与 `send_chat_message_impl` 的 E2E 测试类似的复杂度。闸门逻辑已被
单元测试充分覆盖，brain_bridge 调用路径已被既有 E2E 覆盖，MVP 阶段不再重复。
