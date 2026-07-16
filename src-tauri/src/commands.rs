//! Tauri 命令 + 流式交付（对应 design 第四节）。
//!
//! 用 Tauri 2 的 `ipc::Channel` 做无损流式（点对点，不丢）：
//!   - `ChatStreamEvent` 是 Rust↔前端手工对齐的类型（Phase 1 不上 ts-rs）。
//!   - `send_chat_message` 调 `PiBridge::send_prompt`，把每个 `Delta` 经 Channel 发给前端，
//!     `Done`/`Error` 结束。同时把用户消息 + 助手回复 publish 到 EventBus（供未来模块订阅）。
//!
//! 阶段2a 追加：感知 bridge（订阅 bus 的 `WindowFocused` → emit `perception-update` 给前端，
//! 只发 UI 安全字段）+ `set_perception_paused` 命令（翻转共享的 paused 标志）。

use crate::event_bus::{ChatMessageData, ChatRole, Event, EventBus, Scene};
use crate::pi_bridge::{PiBridge, RpcEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::Emitter;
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
    /// 感知暂停标志（perception 任务与 `set_perception_paused` 命令共享）。
    pub paused: Arc<AtomicBool>,
}

/// 感知更新前端载荷（Tauri 事件 `perception-update`，**UI 安全**）。
///
/// 只发 UI 需要的、非敏感的字段——**不发 title、不发 exe_path**（reliability 2.5 最小暴露）。
/// serde camelCase 对齐前端 `src/types.ts` 的 `PerceptionUpdate`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionUpdatePayload {
    pub process_name: String,
    pub scene: Scene,
    /// 命中敏感黑名单时 true（前端显示"敏感窗口已隐藏"，并隐藏 process_name）。
    pub blocked: bool,
}

/// 屏幕捕获前端载荷（Tauri 事件 `screen-captured`，**UI 安全，不含 image**）。
///
/// 阶段2b：只发"已捕获"这个事实 + 关联窗口上下文，image_base64 只留在 bus（内部可信通道），
/// 绝不发前端（隐私 + 体积，见 design 4.6）。serde camelCase 对齐前端 `src/types.ts` 的
/// `ScreenCaptured`（与 `PerceptionUpdatePayload` 同一套大小写范式，避免同组件两套风格）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCapturedPayload {
    pub process_name: String,
    pub scene: Scene,
    /// Unix 秒（`SystemTime::now()` → `UNIX_EPOCH` 差值）。
    pub captured_at: i64,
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

/// 设置感知暂停/恢复。
///
/// 翻转 `AppState.paused`（perception 任务循环里读取），前端按钮调用。
/// 命令本身不 emit——前端在按钮点击时乐观翻转本地 `paused` 状态，perception 在恢复后
/// 继续发 `perception-update`（载荷里的 `paused` 字段也始终从 AppState 取，保持一致）。
#[tauri::command]
pub fn set_perception_paused(state: tauri::State<'_, AppState>, paused: bool) {
    state.paused.store(paused, Ordering::SeqCst);
    tracing::info!(paused, "perception paused state changed");
}

/// 感知 bridge：订阅 bus → 收 `WindowFocused` → emit `perception-update` 给前端。
///
/// 这是 async 任务主体（不内部 spawn，由 `lib.rs` 经 `tauri::async_runtime::spawn` 起动）。
///
/// **`paused` 不进载荷**：暂停是前端按钮的本地状态（按钮是唯一 toggler），
/// 若随感知事件回灌会与按钮乐观翻转竞态（点按钮→应用获焦→hook 触发 perception-update
/// 带旧 paused→覆盖按钮刚设的值）。Rust 侧的 `AppState.paused` 仍由 `set_perception_paused`
/// 命令维护，供 perception 任务读取；前端本地跟踪 paused 即可，二者经按钮→invoke 保持一致。
///
/// **隐私**：从 `WindowFocusedData` 只取 process_name / scene / blocked 发给前端，
/// **绝不转发 title / exe_path**（即便它们在 bus 上；黑名单命中时它们本来就是空的）。
pub async fn run_perception_bridge(app: tauri::AppHandle, bus: EventBus) {
    let mut rx = bus.subscribe();
    while let Ok(event) = rx.recv().await {
        if let Event::WindowFocused(d) = event {
            let payload = PerceptionUpdatePayload {
                process_name: d.process_name,
                scene: d.scene,
                blocked: d.blocked,
            };
            // emit 失败（前端没监听/已关闭）属于预期，静默忽略。
            let _ = app.emit("perception-update", payload);
        }
    }
}

/// 屏幕捕获 bridge：订阅 bus → 收 `ScreenPerceived` → emit `screen-captured` 给前端。
///
/// 复用 2a `run_perception_bridge` 的模式（各自订阅 bus，互不干扰，见 design 4.6）。
///
/// **隐私**：只转发 process_name / scene / captured_at，**绝不转发 image_base64**——
/// image 只服务未来 Rust 模块（阶段3 视觉理解），bus 是内部可信通道，前端不需要也不该看到。
pub async fn run_screen_captured_bridge(app: tauri::AppHandle, bus: EventBus) {
    let mut rx = bus.subscribe();
    while let Ok(event) = rx.recv().await {
        if let Event::ScreenPerceived(d) = event {
            let captured_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let payload = ScreenCapturedPayload {
                process_name: d.process_name,
                scene: d.scene,
                captured_at,
            };
            // emit 失败（前端没监听/已关闭）属于预期，静默忽略。
            let _ = app.emit("screen-captured", payload);
        }
    }
}
