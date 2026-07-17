//! ConversationSession：热区窗口管理 + 摘要触发 + 上下文组装（对应 design.md 三）。

use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::brain_bridge::{BrainBridge, ChatMessage};
use crate::memory::store::{MemoryStore, Role, Turn};
use crate::memory::summary;

/// 会话配置参数（分辨率衰减窗口）。
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// 热区保留轮数（一对 user+assistant 算一轮）。
    pub hot_window_turns: usize,
    /// 每滑出多少轮触发一次增量摘要。
    pub summary_batch_turns: usize,
    /// 摘要文本超过多少字符触发元压缩。
    pub meta_compress_threshold: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            hot_window_turns: 10,
            summary_batch_turns: 5,
            meta_compress_threshold: 2000,
        }
    }
}

/// 常驻会话——应用内只有一个实例。
pub struct ConversationSession {
    session_id: String,
    store: Arc<MemoryStore>,
    /// 热区：最近若干条消息（内存缓存）。
    hot_window: VecDeque<Turn>,
    /// 当前摘要文本。
    summary: String,
    /// 摘要覆盖到哪个 turn_index（含）。
    summary_covers_up_to: i64,
    /// 下一轮的起始 turn_index。
    next_turn_index: i64,
    /// 尚未摘要的滑出轮数计数器。
    unsummarized_slipped_turns: usize,
    config: SessionConfig,
}

impl ConversationSession {
    /// 从 SQLite 加载历史，重建热区 + 摘要。
    pub async fn load(
        store: Arc<MemoryStore>,
        session_id: &str,
        config: SessionConfig,
    ) -> anyhow::Result<Self> {
        // 加载摘要
        let (summary, summary_covers_up_to) = match store.get_summary(session_id).await? {
            Some((s, c)) => (s, c),
            None => (String::new(), -1),
        };

        // 加载热区：最近 hot_window_turns * 2 条消息（*2 因为一对 = 两条）
        let hot_count = config.hot_window_turns * 2;
        let hot_turns = store.get_recent_turns(session_id, hot_count).await?;

        // 计算下一轮的 turn_index
        let total = store.get_turn_count(session_id).await?;
        let next_turn_index = total; // turn_index 从 0 开始，下一个就是 count

        Ok(Self {
            session_id: session_id.to_string(),
            store,
            hot_window: hot_turns.into(),
            summary,
            summary_covers_up_to,
            next_turn_index,
            unsummarized_slipped_turns: 0,
            config,
        })
    }

    /// 组装上下文消息列表（摘要 + 热区 + 当前消息），传给 BrainBridge。
    pub fn build_messages(&self, user_text: &str) -> Vec<ChatMessage> {
        let mut msgs = Vec::new();

        // 1. 摘要（如果有），以 system message 形式
        if !self.summary.is_empty() {
            msgs.push(ChatMessage::system(format!(
                "以下是此前对话的摘要，供你参考：\n{}",
                self.summary
            )));
        }

        // 2. 热区原文
        for turn in &self.hot_window {
            match turn.role {
                Role::User => msgs.push(ChatMessage::user(&turn.text)),
                Role::Assistant => msgs.push(ChatMessage::assistant(&turn.text)),
            }
        }

        // 3. 当前用户消息
        msgs.push(ChatMessage::user(user_text));
        msgs
    }

    /// 一轮对话完成后调用：持久化 + 更新热区 + 可能触发摘要。
    ///
    /// `bridge` 用于摘要调用（如果触发）。摘要失败不阻塞——log warn 跳过。
    pub async fn add_turn(
        &mut self,
        bridge: &BrainBridge,
        user_text: &str,
        assistant_text: &str,
    ) -> anyhow::Result<()> {
        let user_idx = self.next_turn_index;
        let assistant_idx = self.next_turn_index + 1;

        // 1. 持久化
        self.store
            .insert_turn(&self.session_id, user_idx, Role::User, user_text)
            .await?;
        self.store
            .insert_turn(
                &self.session_id,
                assistant_idx,
                Role::Assistant,
                assistant_text,
            )
            .await?;

        // 2. 更新热区
        let now = chrono_now();
        self.hot_window.push_back(Turn {
            turn_index: user_idx,
            role: Role::User,
            text: user_text.to_string(),
            created_at: now,
        });
        self.hot_window.push_back(Turn {
            turn_index: assistant_idx,
            role: Role::Assistant,
            text: assistant_text.to_string(),
            created_at: now,
        });

        // 3. 热区超限：滑出旧消息
        self.trim_hot_window();

        // 4. 检查是否触发增量摘要
        if self.unsummarized_slipped_turns >= self.config.summary_batch_turns {
            self.try_run_summary(bridge).await;
        }

        self.next_turn_index = assistant_idx + 1;
        Ok(())
    }

    /// Companion 主动吐槽等"助手先开口"消息完成后调用：持久化 + 进入热区。
    ///
    /// 这类消息没有对应的用户输入，但它仍然是会话的一部分；后续用户回怼时，
    /// `build_messages()` 会把这条 assistant 消息作为上下文带给模型。
    pub async fn add_assistant_message(&mut self, assistant_text: &str) -> anyhow::Result<()> {
        let assistant_idx = self.next_turn_index;

        self.store
            .insert_turn(
                &self.session_id,
                assistant_idx,
                Role::Assistant,
                assistant_text,
            )
            .await?;

        self.hot_window.push_back(Turn {
            turn_index: assistant_idx,
            role: Role::Assistant,
            text: assistant_text.to_string(),
            created_at: chrono_now(),
        });

        self.trim_hot_window();
        self.next_turn_index = assistant_idx + 1;
        Ok(())
    }

    /// 获取全部历史（供前端加载）。
    pub async fn get_history(&self) -> anyhow::Result<Vec<Turn>> {
        self.store.get_all_turns(&self.session_id).await
    }

    /// 当前摘要文本（供调试/测试）。
    #[cfg(test)]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// 热区当前条数。
    #[cfg(test)]
    pub fn hot_window_len(&self) -> usize {
        self.hot_window.len()
    }

    fn trim_hot_window(&mut self) {
        let max_messages = self.config.hot_window_turns * 2;
        let mut slipped_messages = 0usize;
        while self.hot_window.len() > max_messages {
            if self.hot_window.pop_front().is_some() {
                slipped_messages += 1;
            }
        }
        if slipped_messages > 0 {
            // 原设计按"一轮=user+assistant两条消息"计数。Companion 主动消息会产生
            // assistant-only turn，这里向上取整，保证滑出内容不会长期不触发摘要。
            self.unsummarized_slipped_turns += slipped_messages.div_ceil(2);
        }
    }

    /// 尝试执行增量摘要。失败时 log warn 跳过，不阻塞对话。
    async fn try_run_summary(&mut self, bridge: &BrainBridge) {
        // 只摘要已经滑出热窗口的轮次。仍在 hot_window 中的原文会由 build_messages 直接
        // 注入上下文；若摘要再次覆盖这些轮次，会造成同一内容以“摘要 + 原文”重复出现。
        let Some((from_idx, to_idx)) = self.summarizable_range() else {
            return;
        };

        let turns = match self.store.get_all_turns(&self.session_id).await {
            Ok(t) => t
                .into_iter()
                .filter(|t| t.turn_index >= from_idx && t.turn_index <= to_idx)
                .collect::<Vec<_>>(),
            Err(e) => {
                tracing::warn!(error = %e, "failed to load turns for summary");
                return;
            }
        };

        if turns.is_empty() {
            self.unsummarized_slipped_turns = 0;
            return;
        }

        match summary::run_incremental_summary(
            bridge,
            &self.summary,
            &turns,
            self.config.meta_compress_threshold,
        )
        .await
        {
            Ok(new_summary) => {
                self.summary = new_summary;
                self.summary_covers_up_to = to_idx;
                self.unsummarized_slipped_turns = 0;

                // 持久化更新后的摘要
                if let Err(e) = self
                    .store
                    .upsert_summary(&self.session_id, &self.summary, self.summary_covers_up_to)
                    .await
                {
                    tracing::warn!(error = %e, "failed to persist updated summary");
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "incremental summary failed, will retry next batch");
            }
        }
    }

    /// 返回本轮允许摘要的闭区间，只覆盖 hot_window 之前的历史。
    fn summarizable_range(&self) -> Option<(i64, i64)> {
        let from_idx = self.summary_covers_up_to + 1;
        let to_idx = self
            .hot_window
            .front()
            .map(|oldest_hot| oldest_hot.turn_index - 1)
            .unwrap_or(self.next_turn_index - 1);

        (from_idx <= to_idx).then_some((from_idx, to_idx))
    }
}

/// 当前 Unix 秒。
fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 线程安全的会话句柄（供 AppState 持有）。
pub type SharedSession = Arc<Mutex<ConversationSession>>;

#[cfg(test)]
mod tests {
    use super::*;

    async fn make_session(config: SessionConfig) -> (Arc<MemoryStore>, ConversationSession) {
        let store = Arc::new(MemoryStore::open_in_memory().await.unwrap());
        let session = ConversationSession::load(store.clone(), "default", config)
            .await
            .unwrap();
        (store, session)
    }

    #[tokio::test]
    async fn build_messages_empty_session() {
        let (_, session) = make_session(SessionConfig::default()).await;
        let msgs = session.build_messages("你好");
        // 空会话：只有当前用户消息
        assert_eq!(msgs.len(), 1);
    }

    #[tokio::test]
    async fn build_messages_with_hot_window_and_summary() {
        let (store, mut session) = make_session(SessionConfig::default()).await;

        // 手动插入摘要
        store
            .upsert_summary("default", "之前聊了天气", 1)
            .await
            .unwrap();
        session.summary = "之前聊了天气".to_string();
        session.summary_covers_up_to = 1;

        // 手动插入热区
        store
            .insert_turn("default", 2, Role::User, "你好")
            .await
            .unwrap();
        store
            .insert_turn("default", 3, Role::Assistant, "你好啊")
            .await
            .unwrap();
        session.hot_window.push_back(Turn {
            turn_index: 2,
            role: Role::User,
            text: "你好".to_string(),
            created_at: 0,
        });
        session.hot_window.push_back(Turn {
            turn_index: 3,
            role: Role::Assistant,
            text: "你好啊".to_string(),
            created_at: 0,
        });

        let msgs = session.build_messages("今天怎么样");
        // 摘要(1) + 热区(2) + 当前(1) = 4 条
        assert_eq!(msgs.len(), 4);
    }

    #[tokio::test]
    async fn hot_window_evicts_when_full() {
        // 小窗口：1 轮热区 = 2 条消息
        let config = SessionConfig {
            hot_window_turns: 1,
            summary_batch_turns: 100, // 不触发摘要
            meta_compress_threshold: 99999,
        };
        let (store, _session) = make_session(config).await;

        // 模拟不调用 add_turn（那需要 BrainBridge），直接操作 store + 手动管理热区
        // 来测试 evict 逻辑——add_turn 的集成测试在 e2e 层做
        store
            .insert_turn("default", 0, Role::User, "第一轮用户")
            .await
            .unwrap();
        store
            .insert_turn("default", 1, Role::Assistant, "第一轮助手")
            .await
            .unwrap();
        store
            .insert_turn("default", 2, Role::User, "第二轮用户")
            .await
            .unwrap();
        store
            .insert_turn("default", 3, Role::Assistant, "第二轮助手")
            .await
            .unwrap();

        // 加载回来，热区应该只有最近 2 条（1 轮）
        let session2 = ConversationSession::load(
            store.clone(),
            "default",
            SessionConfig {
                hot_window_turns: 1,
                summary_batch_turns: 100,
                meta_compress_threshold: 99999,
            },
        )
        .await
        .unwrap();

        assert_eq!(session2.hot_window_len(), 2);
        let turns: Vec<_> = session2.hot_window.iter().collect();
        assert_eq!(turns[0].text, "第二轮用户");
        assert_eq!(turns[1].text, "第二轮助手");

        // 全部 4 条都在 SQLite 里（不物理删除）
        assert_eq!(store.get_turn_count("default").await.unwrap(), 4);
    }

    #[tokio::test]
    async fn load_rebuilds_from_persisted_data() {
        let (store, _) = make_session(SessionConfig::default()).await;

        // 插入一些数据
        store
            .insert_turn("default", 0, Role::User, "历史用户")
            .await
            .unwrap();
        store
            .insert_turn("default", 1, Role::Assistant, "历史助手")
            .await
            .unwrap();
        store
            .upsert_summary("default", "历史摘要", 1)
            .await
            .unwrap();

        // 重新 load
        let session = ConversationSession::load(store.clone(), "default", SessionConfig::default())
            .await
            .unwrap();

        assert_eq!(session.summary(), "历史摘要");
        assert_eq!(session.hot_window_len(), 2);
        assert_eq!(session.next_turn_index, 2);
    }

    #[tokio::test]
    async fn summary_range_stops_before_hot_window() {
        let config = SessionConfig {
            hot_window_turns: 2,
            summary_batch_turns: 1,
            meta_compress_threshold: 99999,
        };
        let (_, mut session) = make_session(config).await;

        for turn_index in 0..6 {
            session.hot_window.push_back(Turn {
                turn_index,
                role: if turn_index % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                },
                text: format!("turn-{turn_index}"),
                created_at: 0,
            });
        }
        session.next_turn_index = 6;
        session.trim_hot_window();

        assert_eq!(session.hot_window.front().unwrap().turn_index, 2);
        assert_eq!(session.summarizable_range(), Some((0, 1)));

        session.summary_covers_up_to = 1;
        assert_eq!(session.summarizable_range(), None);
    }

    #[tokio::test]
    async fn assistant_only_message_enters_next_context() {
        let (_, mut session) = make_session(SessionConfig::default()).await;

        session
            .add_assistant_message("你又开始折腾设置了？")
            .await
            .unwrap();

        let msgs = session.build_messages("我就折腾，怎么了？");
        assert_eq!(msgs.len(), 2);
        assert_eq!(
            msgs[0].role,
            crate::brain_bridge::protocol::ChatRole::Assistant
        );
        assert_eq!(msgs[0].text, "你又开始折腾设置了？");
        assert_eq!(msgs[1].role, crate::brain_bridge::protocol::ChatRole::User);
        assert_eq!(msgs[1].text, "我就折腾，怎么了？");
    }
}
