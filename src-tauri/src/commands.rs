//! Tauri 命令 + 流式交付（对应 design 第四节）。
//!
//! 用 Tauri 2 的 `ipc::Channel` 做无损流式（点对点，不丢）：
//!   - `ChatStreamEvent` 是 Rust↔前端手工对齐的类型（Phase 1 不上 ts-rs）。
//!   - `send_chat_message` 调 `PiBridge::send_prompt`，把每个 `Delta` 经 Channel 发给前端，
//!     `Done`/`Error` 结束。同时把用户消息 + 助手回复 publish 到 EventBus（供未来模块订阅）。

use crate::event_bus::{ChatMessageData, ChatRole, Event, EventBus};
use crate::pi_bridge::{PiBridge, RpcEvent};
use tauri::ipc::Channel;

/// 流式对话事件（经 Tauri `ipc::Channel` 发给前端，**点对点无损**）。
///
/// 序列化 tag = `kind`，camelCase：`{"kind":"delta","text":"..."}` /
/// `{"kind":"done"}` / `{"kind":"error","message":"..."}`。前端 TS 类型见 `src/types.ts`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatStreamEvent {
    Delta { text: String },
    Done,
    Error { message: String },
}

/// 应用级共享状态（经 `tauri::Builder::manage` 注入）。
pub struct AppState {
    pub bus: EventBus,
    pub pi_bridge: PiBridge,
}

/// 发送一条对话消息，经 Pi（GLM）流式回复。
///
/// 对应 PRD AC「端到端：UI 输入文字，Pi 流式回复逐字显示」。
#[tauri::command]
pub async fn send_chat_message(
    state: tauri::State<'_, AppState>,
    message: String,
    on_event: Channel<ChatStreamEvent>,
) -> Result<(), String> {
    // 取出所需句柄的 clone（State 借用按 NLL 在此之后即结束，不会跨 await 持有）。
    let bus = state.bus.clone();
    let bridge = state.pi_bridge.clone();

    // 用户消息 publish 到事件总线（供未来模块订阅；Phase 1 best-effort）。
    bus.publish(Event::ChatMessage(ChatMessageData {
        role: ChatRole::User,
        text: message.clone(),
    }));

    let mut rx = bridge.send_prompt(&message).await.map_err(|e| {
        // 启动/发送失败：经 Channel 通知前端，同时把错误字符串作为命令返回值。
        let msg = e.to_string();
        let _ = on_event.send(ChatStreamEvent::Error {
            message: msg.clone(),
        });
        msg
    })?;

    let mut assistant_text = String::new();
    while let Some(ev) = rx.recv().await {
        match ev {
            RpcEvent::Delta(t) => {
                assistant_text.push_str(&t);
                on_event
                    .send(ChatStreamEvent::Delta { text: t })
                    .map_err(|e| e.to_string())?;
            }
            RpcEvent::End => {
                on_event
                    .send(ChatStreamEvent::Done)
                    .map_err(|e| e.to_string())?;
                break;
            }
            RpcEvent::Error(m) => {
                on_event
                    .send(ChatStreamEvent::Error { message: m })
                    .map_err(|e| e.to_string())?;
                break;
            }
        }
    }

    // 助手回复 publish 到事件总线（best-effort）。
    if !assistant_text.is_empty() {
        bus.publish(Event::ChatMessage(ChatMessageData {
            role: ChatRole::Assistant,
            text: assistant_text,
        }));
    }

    Ok(())
}
