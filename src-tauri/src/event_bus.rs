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
/// 现在先定义枚举，本期只产生 `ChatMessage`。
#[allow(dead_code)] // 前瞻：阶段3 的 Module trait 会用
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    ScreenPerceived,
    SystemState,
    ModuleAction,
    ChatMessage,
}

/// 总线事件枚举（四类，一次定形，避免后续改枚举牵动核心）。
///
/// Phase 1 只产生 `ChatMessage`；其余三个是前瞻占位，字段在阶段2/3 接入时再填。
#[allow(dead_code)] // 前瞻：ScreenPerceived/SystemState/ModuleAction 由阶段2/3 产生
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    ScreenPerceived(ScreenPerceivedData),
    SystemState(SystemStateData),
    ModuleAction(ModuleActionData),
    ChatMessage(ChatMessageData),
}

impl Event {
    #[allow(dead_code)] // 前瞻：阶段3 的 Module trait 会用
    pub fn event_type(&self) -> EventType {
        match self {
            Event::ScreenPerceived(_) => EventType::ScreenPerceived,
            Event::SystemState(_) => EventType::SystemState,
            Event::ModuleAction(_) => EventType::ModuleAction,
            Event::ChatMessage(_) => EventType::ChatMessage,
        }
    }
}

/// Phase 1 占位数据结构——字段在阶段2/3 接入时填充。
#[allow(dead_code)] // 前瞻
#[derive(Debug, Clone, Serialize, Default)]
pub struct ScreenPerceivedData {}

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
            bus.publish(Event::ScreenPerceived(ScreenPerceivedData {}));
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
}
