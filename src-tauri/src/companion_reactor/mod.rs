//! Companion 反应器模块（对应 PRD `07-16-companion-reactor`）。
//!
//! 职责：订阅 EventBus 的感知事件 → 冷却/概率闸门过滤 → 调用 brain_bridge 生成吐槽 →
//! 写入 ConversationSession → emit `companion-reaction` 给前端聊天框。
//!
//! 组成：
//!   - `reactor`：闸门逻辑（`CompanionReactor`、`CompanionReactorConfig`、`should_react`）
//!   - `persona`：人设 prompt + 场景描述 + prompt 构建
//!   - 门面 `run_companion_reactor`：事件循环主体（由 `lib.rs` spawn）
//!
//! 与 perception bridge / screen-captured bridge 的关系：
//! 三者各自独立订阅 bus，互不干扰。perception bridge 负责把 `WindowFocused` 转成
//! UI 安全的 `perception-update`；reactor 额外消费同一事件来决定是否触发吐槽。
//! 这是 pub/sub 解耦的预期行为（一个事件可以有多个消费者）。
//!
//! **串行化**：brain_bridge 内部有 `prompt_lock`，reactor 和聊天共享同一个网关。
//! 如果用户正在聊天时 reactor 触发了，reactor 的 `send_prompt` 会自动排队等待
//! （`OwnedMutexGuard`），不会冲突。

pub mod persona;
pub mod reactor;

pub use reactor::{CompanionReactor, CompanionReactorConfig};

use crate::brain_bridge::{BrainBridge, RpcEvent};
use crate::event_bus::{ChatMessageData, ChatRole, Event, EventBus, Scene};
use crate::memory::session::SharedSession;
use tauri::Emitter;

/// 前端反应载荷（Tauri 事件 `companion-reaction`，**UI 安全**）。
///
/// 前端把它作为一条 assistant 消息追加进聊天框；后端也会先写入
/// `ConversationSession`，确保用户接着回怼时模型能看到这句吐槽。
///
/// serde camelCase 对齐前端 `src/types.ts` 的 `CompanionReaction`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionReactionPayload {
    /// 反应文本（LLM 生成的吐槽内容）。
    pub text: String,
    /// 触发反应的场景。
    pub scene: Scene,
    /// Unix 秒。
    pub timestamp: i64,
}

/// 生成一个 [0.0, 1.0) 的伪随机浮点数。
///
/// 不引入 `rand` crate——用 `SystemTime` 纳秒做种子，xorshift64 做散列。
/// 对于"概率闸门"这个低频、非安全场景足够了。
fn nano_roll(seed: &mut u64) -> f64 {
    // xorshift64：简单、快速、无需外部依赖。
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    // 映射到 [0.0, 1.0)。
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// 初始化 xorshift64 种子（不能为 0）。
fn init_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15); // 黄金比例常数兜底
    // 保证非零（xorshift64 种子为 0 会永远输出 0）。
    if nanos == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        nanos
    }
}

/// Companion 反应器事件循环（async，不内部 spawn——由 `lib.rs` 经
/// `tauri::async_runtime::spawn` 起动）。
///
/// 数据流：
///   1. 订阅 EventBus。
///   2. 收到 `WindowFocused` 或 `ScreenPerceived` 事件 → 提取 scene。
///   3. `blocked == true`（敏感窗口）→ 跳过。
///   4. `CompanionReactor::should_react(scene, roll)` → false → 跳过。
///   5. 构建 prompt（人设 + 场景上下文）→ `brain_bridge.send_prompt`。
///   6. 收集 delta → 拼成完整文本 → 写入 ConversationSession → emit 给前端聊天框。
///   7. 失败（网关错误/超时）→ 静默跳过（log warn）。
pub async fn run_companion_reactor(
    app: tauri::AppHandle,
    bus: EventBus,
    bridge: BrainBridge,
    session: SharedSession,
    config: CompanionReactorConfig,
) {
    let mut rx = bus.subscribe();
    let mut reactor = CompanionReactor::new(config);
    let mut seed = init_seed();

    while let Ok(event) = rx.recv().await {
        // 提取 scene + process_name + blocked 标志。
        let (scene, process_name, blocked) = match &event {
            Event::WindowFocused(d) => (d.scene, d.process_name.as_str(), d.blocked),
            Event::ScreenPerceived(d) => (d.scene, d.process_name.as_str(), false),
            _ => continue,
        };

        // 敏感窗口：绝不触发反应（隐私边界）。
        if blocked {
            continue;
        }

        // 闸门决策。
        let roll = nano_roll(&mut seed);
        if !reactor.should_react(scene, roll) {
            continue;
        }

        tracing::info!(
            scene = ?scene,
            process_name = %process_name,
            "companion reactor: triggered, calling brain bridge"
        );

        // 构建 prompt 并调用大脑网关。
        let messages = persona::build_reaction_messages(process_name, scene);
        let reply = match bridge.send_prompt(&messages).await {
            Ok(mut event_rx) => {
                let mut text = String::new();
                let mut ok = true;
                while let Some(ev) = event_rx.recv().await {
                    match ev {
                        RpcEvent::Delta(t) => text.push_str(&t),
                        RpcEvent::End => break,
                        RpcEvent::Error(m) => {
                            tracing::warn!(error = %m, "companion reactor: brain bridge error event");
                            ok = false;
                            break;
                        }
                        RpcEvent::Configured => continue,
                    }
                }
                if ok && !text.trim().is_empty() {
                    Some(text)
                } else {
                    None
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "companion reactor: send_prompt failed");
                None
            }
        };

        // 有内容则先写入会话，再 emit 给前端。
        if let Some(text) = reply {
            {
                let mut session = session.lock().await;
                if let Err(e) = session.add_assistant_message(&text).await {
                    tracing::warn!(error = %e, "companion reactor: failed to persist reaction");
                }
            }
            bus.publish(Event::ChatMessage(ChatMessageData {
                role: ChatRole::Assistant,
                text: text.clone(),
            }));

            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let payload = CompanionReactionPayload {
                text,
                scene,
                timestamp,
            };
            // emit 失败（前端没监听/已关闭）属于预期，静默忽略。
            let _ = app.emit("companion-reaction", payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nano_roll_produces_values_in_unit_range() {
        let mut seed = init_seed();
        for _ in 0..1000 {
            let r = nano_roll(&mut seed);
            assert!((0.0..1.0).contains(&r), "roll out of range: {r}");
        }
    }

    #[test]
    fn nano_roll_changes_between_calls() {
        let mut seed = 42;
        let r1 = nano_roll(&mut seed);
        let r2 = nano_roll(&mut seed);
        assert_ne!(r1, r2, "consecutive rolls should differ");
    }

    #[test]
    fn init_seed_nonzero() {
        let s = init_seed();
        assert_ne!(s, 0, "seed must not be zero (xorshift64 degenerate)");
    }

    #[test]
    fn companion_reaction_payload_serializes_camel_case() {
        let payload = CompanionReactionPayload {
            text: "又在写 bug".to_string(),
            scene: Scene::Coding,
            timestamp: 1700000000,
        };
        let json = serde_json::to_string(&payload).unwrap();
        assert!(json.contains("\"text\""));
        assert!(json.contains("\"scene\""));
        assert!(json.contains("\"timestamp\""));
        assert!(json.contains("\"coding\""));
    }
}
