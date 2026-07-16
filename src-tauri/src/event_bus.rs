//! 事件总线（对应 `architecture.md` 4.1 + `architecture-reliability.md` 2.4）。
//!
//! ## 可靠性分级（Phase 1 落地方式）
//!
//! Phase 1 没有持久化层（记忆 / SQLite 是阶段5+），无法做"先落盘再广播"的真正无损。
//! 所以分级在 Phase 1 这样落地：
//!
//! | 事件               | Phase 1 交付路径                                                                     | 保证                                          |
//! |--------------------|--------------------------------------------------------------------------------------|-----------------------------------------------|
//! | `ChatMessage`（不可丢） | **不靠总线交付给 UI**——对话回复走 Tauri `ipc::Channel`（点对点、无损，见 `commands.rs`） | UI 一定能收到完整流                            |
//! | `ScreenPerceived` 等（可丢） | `broadcast` 通道，慢订阅者会丢旧消息                                                  | 预期行为（旧的感知结果过时无所谓）              |
//!
//! `EventBus` 本身 = 一个 `broadcast::Sender`（容量 256，减少误丢）。它的作用是为后续
//! 感知 / 模块订阅提供解耦总线；Phase 1 里 `ChatMessage` 也会 publish 上来（供未来模块订阅），
//! 但带 `TODO(memory)` 注释说明此刻是 best-effort。

use serde::Serialize;
use tokio::sync::broadcast;

/// broadcast 容量：取较大值减少慢订阅者误丢可丢弃事件。
pub const BROADCAST_CAPACITY: usize = 256;

/// 事件种类标识，供未来 `Module::handles()` 过滤订阅（对应 design 2.1）。
#[allow(dead_code)] // 前瞻：阶段3 的 Module trait 会用
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    WindowFocused,
    ScreenPerceived,
    SystemState,
    ModuleAction,
    ChatMessage,
    VoiceInputPartial,
    VoiceInputFinal,
    AssistantSpeaking,
    AssistantSpeechDone,
    InterruptDetected,
}

/// 总线事件枚举（一次定形，避免后续改枚举牵动核心）。
///
/// 阶段2a 产生 `WindowFocused`；`ChatMessage` 在阶段1 已接入；
/// `ScreenPerceived`/`SystemState`/`ModuleAction` 仍是前瞻占位，字段在阶段2b/3 接入时再填。
/// 语音事件（`VoiceInputPartial` 等）是 `voice-pipeline-scaffold` 定义的前瞻类型，
/// 本轮不构造，只确保枚举编译通过（对应 `architecture-voice.md` 六、）。
#[allow(dead_code)] // 前瞻：ScreenPerceived/SystemState/ModuleAction/语音事件 待后续接入
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    WindowFocused(WindowFocusedData),
    ScreenPerceived(ScreenPerceivedData),
    SystemState(SystemStateData),
    ModuleAction(ModuleActionData),
    ChatMessage(ChatMessageData),
    VoiceInputPartial(VoiceInputPartialData),
    VoiceInputFinal(VoiceInputFinalData),
    AssistantSpeaking(AssistantSpeakingData),
    AssistantSpeechDone(AssistantSpeechDoneData),
    InterruptDetected(InterruptDetectedData),
}

impl Event {
    #[allow(dead_code)] // 前瞻：阶段3 的 Module trait 会用
    pub fn event_type(&self) -> EventType {
        match self {
            Event::WindowFocused(_) => EventType::WindowFocused,
            Event::ScreenPerceived(_) => EventType::ScreenPerceived,
            Event::SystemState(_) => EventType::SystemState,
            Event::ModuleAction(_) => EventType::ModuleAction,
            Event::ChatMessage(_) => EventType::ChatMessage,
            Event::VoiceInputPartial(_) => EventType::VoiceInputPartial,
            Event::VoiceInputFinal(_) => EventType::VoiceInputFinal,
            Event::AssistantSpeaking(_) => EventType::AssistantSpeaking,
            Event::AssistantSpeechDone(_) => EventType::AssistantSpeechDone,
            Event::InterruptDetected(_) => EventType::InterruptDetected,
        }
    }
}

/// 屏幕内容感知事件（阶段2b 产生）。
///
/// **隐私（reliability 2.5）**：`image_base64` 是屏幕内容（可能含敏感信息），**只在内存**——
/// 不落盘、不进 tracing、不发前端（前端走 `commands.rs` 的轻量 `ScreenCapturedPayload`）。
/// bus 是内部可信通道，服务未来 Rust 模块（阶段3 视觉理解）。
///
/// `image_base64` 为标准 base64 编码的 PNG，可直接作为视觉 API 的 image 输入（阶段3）。
#[derive(Debug, Clone, Serialize)]
pub struct ScreenPerceivedData {
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
    pub process_name: String,
    pub scene: Scene,
    pub pid: u32,
}

#[allow(dead_code)] // 前瞻
#[derive(Debug, Clone, Serialize, Default)]
pub struct SystemStateData {}

#[allow(dead_code)] // 前瞻
#[derive(Debug, Clone, Serialize, Default)]
pub struct ModuleActionData {}

#[derive(Debug, Clone, Serialize)]
pub struct ChatMessageData {
    pub role: ChatRole,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
}

// ───────────────────────── 语音事件（architecture-voice.md 六、） ─────────────────────────
// 前瞻定义：本轮不构造，只确保类型编译通过。

/// 流式识别中间结果（VAD 判定"还在说"时持续输出 partial 文字）。
#[derive(Debug, Clone, Serialize)]
pub struct VoiceInputPartialData {
    /// 当前已识别的部分文字（未定稿，可能随后续帧变化）。
    pub text: String,
}

/// 一句话识别完成（VAD 判定 SpeechEnded 后，STT 输出最终文字）。
#[derive(Debug, Clone, Serialize)]
pub struct VoiceInputFinalData {
    /// 这句话的最终识别文字。
    pub text: String,
}

/// TTS 开始播放（助手开始说话，供 UI 显示"正在说话"动画）。
#[derive(Debug, Clone, Serialize)]
pub struct AssistantSpeakingData {}

/// TTS 播放结束（供 UI 恢复"空闲/监听"状态）。
#[derive(Debug, Clone, Serialize)]
pub struct AssistantSpeechDoneData {}

/// 用户打断检测（VAD 在 TTS 播放期间检测到新语音活动 → 中断 TTS + 取消 LLM 生成）。
#[derive(Debug, Clone, Serialize)]
pub struct InterruptDetectedData {}

/// 场景判别（对应 architecture.md 4.2 window_tracker 职责）。
///
/// 在事件总线层定义，是 `WindowFocusedData` 的字段类型；`perception` 模块 re-export 复用，
/// 避免反向依赖（perception → event_bus 已经存在，不可双向）。
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    Coding,
    Browsing,
    Reading,
    Terminal,
    FileExplorer,
    Communication,
    #[default]
    Unknown,
}

/// 窗口聚焦事件载荷（阶段2a 产生）。
///
/// **隐私注意（reliability 2.5）**：`title` / `exe_path` 可能含敏感内容，**绝不进日志、不落盘**，
/// 只在内存中流经事件总线（bus 是内部可信通道，服务未来 Rust 模块）。发给前端时由
/// `commands.rs` 的 `PerceptionUpdatePayload` 精简（只 process_name + scene）。
///
/// **黑名单**：命中敏感窗口时 `blocked=true` 且 `title`/`exe_path` 被**清空**（redacted）——
/// 既给前端"已屏蔽"信号，又避免把敏感标题泄露给未来订阅 bus 的模块（design 4.3）。
#[derive(Debug, Clone, Serialize)]
pub struct WindowFocusedData {
    pub process_name: String,
    #[allow(dead_code)] // 前瞻：阶段2b/3 的模块订阅 bus 时会读
    pub title: String,
    #[allow(dead_code)] // 前瞻：内部/调试用
    pub exe_path: Option<String>,
    pub pid: u32,
    pub scene: Scene,
    pub blocked: bool,
}

/// 事件总线：基于 `tokio::sync::broadcast`。
///
/// 对应 `architecture-reliability.md` 2.4：`broadcast` 在订阅者处理慢时会丢消息而非背压，
/// 适合可丢弃事件（`ScreenPerceived` 等）。**不可丢弃的 `ChatMessage` 不依赖此总线交付给 UI**，
/// UI 的无损交付由 `commands.rs` 的 Tauri `ipc::Channel` 保证。
#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Event>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self { tx }
    }

    /// 订阅事件流。每个订阅者独立，慢订阅者只会丢自己的旧消息，不影响其他订阅者。
    #[allow(dead_code)] // 前瞻：阶段2/3 的模块订阅会用
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    /// 广播事件。
    ///
    /// `broadcast::send` 在无订阅者或订阅者 lagging 时返回 `Err`，属于预期行为
    ///（droppable 语义），这里静默忽略。
    ///
    /// **注意（TODO memory）**：`ChatMessage` 在这里 publish 当前是 best-effort。
    /// 等记忆子系统（SQLite）落地后，应改为 persist-then-broadcast（先写库再广播），
    /// 见 `architecture-reliability.md` 2.4。Phase 1 对 UI 的无损交付由
    /// `commands.rs` 的 Tauri Channel 保证，不依赖此处。
    pub fn publish(&self, event: Event) {
        let _ = self.tx.send(event);
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn subscribe_and_publish_basic() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        bus.publish(Event::SystemState(SystemStateData {}));
        let got = rx.recv().await.expect("should receive published event");
        match got {
            Event::SystemState(_) => {}
            other => panic!("expected SystemState, got {other:?}"),
        }
        assert_eq!(got.event_type(), EventType::SystemState);
    }

    /// droppable 语义验证（对应 `architecture-reliability.md` 2.4）：
    /// 一个 lagging 订阅者，在总线连发超过容量的可丢弃事件时，只能收到最近 capacity 条，
    /// 旧的被丢弃。证明可丢语义成立。
    #[tokio::test]
    async fn droppable_events_are_lost_for_lagging_subscriber() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe();

        // 连发 capacity + 额外条数；不读 → 接收者 lagging。
        let extra = 20;
        let total = BROADCAST_CAPACITY + extra;
        for _ in 0..total {
            bus.publish(Event::ScreenPerceived(ScreenPerceivedData {
                image_base64: String::new(),
                width: 0,
                height: 0,
                process_name: "Code".to_string(),
                scene: Scene::Coding,
                pid: 1,
            }));
        }

        // lagging 接收者最多只能拿到 capacity 条（丢掉了最早的 extra 条）。
        let mut received = 0usize;
        while let Ok(_ev) = rx.try_recv() {
            received += 1;
        }
        assert!(
            received <= BROADCAST_CAPACITY,
            "lagging subscriber should receive at most capacity ({BROADCAST_CAPACITY}) events, got {received}"
        );
        assert!(
            received < total,
            "lagging subscriber should have lost some of the {total} events, got {received}"
        );
    }

    /// 每个订阅者独立：一个慢、一个快，快的能收到全部。
    #[tokio::test]
    async fn independent_subscribers() {
        let bus = EventBus::new();
        let mut fast = bus.subscribe();
        let n = 5;
        for _ in 0..n {
            bus.publish(Event::SystemState(SystemStateData {}));
        }
        let mut count = 0;
        while fast.try_recv().is_ok() {
            count += 1;
        }
        assert_eq!(count, n);
    }

    /// 阶段2a：WindowFocused 收发 + event_type 映射。
    #[tokio::test]
    async fn window_focused_publish_and_event_type() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        bus.publish(Event::WindowFocused(WindowFocusedData {
            process_name: "Code".to_string(),
            title: "main.rs".to_string(),
            exe_path: Some("/usr/bin/code".to_string()),
            pid: 1234,
            scene: Scene::Coding,
            blocked: false,
        }));
        let got = rx.recv().await.expect("should receive WindowFocused");
        match &got {
            Event::WindowFocused(d) => {
                assert_eq!(d.process_name, "Code");
                assert_eq!(d.scene, Scene::Coding);
                assert_eq!(d.pid, 1234);
            }
            other => panic!("expected WindowFocused, got {other:?}"),
        }
        assert_eq!(got.event_type(), EventType::WindowFocused);
    }

    /// 阶段2b：ScreenPerceived 收发 + event_type 映射（对应 implement A3）。
    #[tokio::test]
    async fn screen_perceived_publish_and_event_type() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        bus.publish(Event::ScreenPerceived(ScreenPerceivedData {
            image_base64: "fakebase64".to_string(),
            width: 800,
            height: 600,
            process_name: "Code".to_string(),
            scene: Scene::Coding,
            pid: 1234,
        }));
        let got = rx.recv().await.expect("should receive ScreenPerceived");
        match &got {
            Event::ScreenPerceived(d) => {
                assert_eq!(d.image_base64, "fakebase64");
                assert_eq!(d.width, 800);
                assert_eq!(d.height, 600);
                assert_eq!(d.process_name, "Code");
                assert_eq!(d.scene, Scene::Coding);
                assert_eq!(d.pid, 1234);
            }
            other => panic!("expected ScreenPerceived, got {other:?}"),
        }
        assert_eq!(got.event_type(), EventType::ScreenPerceived);
    }
}
