//! SQLite 持久化层（对应 design.md 二、数据模型）。
//!
//! 三张表：
//!   - `conversation_turns`：原始轮次（永不删除）
//!   - `session_summaries`：温区摘要（每 session 一行）
//!   - `facts`：冷区骨架（本轮只 INSERT 不消费）
//!
//! 所有 DB 操作走 `tokio::task::spawn_blocking`（rusqlite 是同步的）。

use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

/// 对话轮次中的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "assistant" => Role::Assistant,
            _ => Role::User,
        }
    }
}

/// 一条原始轮次记录（对应 `conversation_turns` 表的一行）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Turn {
    pub turn_index: i64,
    pub role: Role,
    pub text: String,
    pub created_at: i64,
}

/// SQLite 持久化层。用 `Arc<Mutex<Connection>>` 保护（单用户低频写，不需要连接池）。
pub struct MemoryStore {
    conn: Arc<Mutex<rusqlite::Connection>>,
}

impl MemoryStore {
    /// 打开（或创建）指定路径的 SQLite 数据库，并执行迁移。
    pub async fn open(db_path: &Path) -> anyhow::Result<Self> {
        let path = db_path.to_path_buf();
        let conn = tokio::task::spawn_blocking(move || -> anyhow::Result<rusqlite::Connection> {
            let conn = rusqlite::Connection::open(&path)?;
            apply_migrations(&conn)?;
            Ok(conn)
        })
        .await??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// 内存数据库（仅供测试用）。
    #[cfg(test)]
    pub async fn open_in_memory() -> anyhow::Result<Self> {
        let conn = rusqlite::Connection::open_in_memory()?;
        apply_migrations(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// 插入一条轮次记录。
    pub async fn insert_turn(
        &self,
        session_id: &str,
        turn_index: i64,
        role: Role,
        text: &str,
    ) -> anyhow::Result<()> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let text = text.to_string();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let conn = conn.blocking_lock();
            conn.execute(
                "INSERT INTO conversation_turns (session_id, turn_index, role, text, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    session_id,
                    turn_index,
                    role.as_str(),
                    text,
                    chrono_now(),
                ],
            )?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    /// 查询指定 session 的全部轮次（按 turn_index 升序）。
    pub async fn get_all_turns(&self, session_id: &str) -> anyhow::Result<Vec<Turn>> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let turns = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<Turn>> {
            let conn = conn.blocking_lock();
            let mut stmt = conn.prepare(
                "SELECT turn_index, role, text, created_at \
                 FROM conversation_turns WHERE session_id = ?1 ORDER BY turn_index ASC",
            )?;
            let rows = stmt.query_map(rusqlite::params![session_id], |row| {
                let role_str: String = row.get(1)?;
                Ok(Turn {
                    turn_index: row.get(0)?,
                    role: Role::from_str(&role_str),
                    text: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?;
            let mut turns = Vec::new();
            for row in rows {
                turns.push(row?);
            }
            Ok(turns)
        })
        .await??;
        Ok(turns)
    }

    /// 查询最近 N 条轮次（按 turn_index 降序取，返回时升序排列）。
    pub async fn get_recent_turns(
        &self,
        session_id: &str,
        count: usize,
    ) -> anyhow::Result<Vec<Turn>> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let turns = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<Turn>> {
            let conn = conn.blocking_lock();
            let mut stmt = conn.prepare(
                "SELECT turn_index, role, text, created_at FROM conversation_turns \
                 WHERE session_id = ?1 ORDER BY turn_index DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(rusqlite::params![session_id, count as i64], |row| {
                let role_str: String = row.get(1)?;
                Ok(Turn {
                    turn_index: row.get(0)?,
                    role: Role::from_str(&role_str),
                    text: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?;
            let mut turns: Vec<Turn> = rows.collect::<Result<Vec<_>, _>>()?;
            turns.reverse(); // DESC → ASC
            Ok(turns)
        })
        .await??;
        Ok(turns)
    }

    /// 查询 session 的轮次总数。
    pub async fn get_turn_count(&self, session_id: &str) -> anyhow::Result<i64> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let count = tokio::task::spawn_blocking(move || -> anyhow::Result<i64> {
            let conn = conn.blocking_lock();
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM conversation_turns WHERE session_id = ?1",
                rusqlite::params![session_id],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .await??;
        Ok(count)
    }

    /// UPSERT 摘要（每 session 只有一行）。
    pub async fn upsert_summary(
        &self,
        session_id: &str,
        summary: &str,
        covers_up_to: i64,
    ) -> anyhow::Result<()> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let summary = summary.to_string();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let conn = conn.blocking_lock();
            conn.execute(
                "INSERT INTO session_summaries (session_id, summary, covers_up_to, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(session_id) DO UPDATE SET \
                 summary = excluded.summary, covers_up_to = excluded.covers_up_to, \
                 updated_at = excluded.updated_at",
                rusqlite::params![session_id, summary, covers_up_to, chrono_now()],
            )?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    /// 读取摘要。返回 `(summary_text, covers_up_to)` 或 `None`。
    pub async fn get_summary(&self, session_id: &str) -> anyhow::Result<Option<(String, i64)>> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<(String, i64)>> {
            let conn = conn.blocking_lock();
            let result = conn.query_row(
                "SELECT summary, covers_up_to FROM session_summaries WHERE session_id = ?1",
                rusqlite::params![session_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            );
            match result {
                Ok(val) => Ok(Some(val)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e.into()),
            }
        })
        .await??;
        Ok(result)
    }

    /// 插入一条事实条目（冷区骨架，本轮只写不读）。
    #[allow(dead_code)]
    pub async fn insert_fact(
        &self,
        session_id: &str,
        category: Option<&str>,
        content: &str,
    ) -> anyhow::Result<()> {
        let conn = self.conn.clone();
        let session_id = session_id.to_string();
        let category = category.map(|s| s.to_string());
        let content = content.to_string();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let conn = conn.blocking_lock();
            conn.execute(
                "INSERT INTO facts (session_id, category, content, created_at) \
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![session_id, category, content, chrono_now()],
            )?;
            Ok(())
        })
        .await??;
        Ok(())
    }
}

/// 迁移：用 `PRAGMA user_version` 做版本管理，DDL 全部 `IF NOT EXISTS`（幂等）。
fn apply_migrations(conn: &rusqlite::Connection) -> anyhow::Result<()> {
    let current_version: i64 =
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if current_version < 1 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_turns (\
                 id INTEGER PRIMARY KEY AUTOINCREMENT,\
                 session_id TEXT NOT NULL DEFAULT 'default',\
                 turn_index INTEGER NOT NULL,\
                 role TEXT NOT NULL,\
                 text TEXT NOT NULL,\
                 created_at INTEGER NOT NULL\
             );\
             CREATE INDEX IF NOT EXISTS idx_turns_session \
                 ON conversation_turns(session_id, turn_index);\
             \
             CREATE TABLE IF NOT EXISTS session_summaries (\
                 id INTEGER PRIMARY KEY AUTOINCREMENT,\
                 session_id TEXT NOT NULL DEFAULT 'default',\
                 summary TEXT NOT NULL,\
                 covers_up_to INTEGER NOT NULL,\
                 updated_at INTEGER NOT NULL\
             );\
             CREATE UNIQUE INDEX IF NOT EXISTS idx_summary_session \
                 ON session_summaries(session_id);\
             \
             CREATE TABLE IF NOT EXISTS facts (\
                 id INTEGER PRIMARY KEY AUTOINCREMENT,\
                 session_id TEXT NOT NULL DEFAULT 'default',\
                 category TEXT,\
                 content TEXT NOT NULL,\
                 created_at INTEGER NOT NULL\
             );",
        )?;
        conn.execute("PRAGMA user_version = 1", [])?;
    }

    Ok(())
}

/// 当前 Unix 秒（不用 chrono 依赖，直接 std）。
fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn store_crud_roundtrip() {
        let store = MemoryStore::open_in_memory().await.unwrap();

        // 空库
        assert_eq!(store.get_turn_count("default").await.unwrap(), 0);
        assert!(store.get_summary("default").await.unwrap().is_none());

        // 插入 4 条（2 轮）
        store
            .insert_turn("default", 0, Role::User, "你好")
            .await
            .unwrap();
        store
            .insert_turn("default", 1, Role::Assistant, "你好啊")
            .await
            .unwrap();
        store
            .insert_turn("default", 2, Role::User, "今天天气")
            .await
            .unwrap();
        store
            .insert_turn("default", 3, Role::Assistant, "晴天")
            .await
            .unwrap();

        assert_eq!(store.get_turn_count("default").await.unwrap(), 4);

        // 全量查询
        let all = store.get_all_turns("default").await.unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].text, "你好");
        assert_eq!(all[0].role, Role::User);
        assert_eq!(all[3].text, "晴天");
        assert_eq!(all[3].role, Role::Assistant);

        // 最近 2 条
        let recent = store.get_recent_turns("default", 2).await.unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].text, "今天天气"); // 升序排列
        assert_eq!(recent[1].text, "晴天");

        // 摘要 UPSERT
        store
            .upsert_summary("default", "用户问了天气", 3)
            .await
            .unwrap();
        let (summary, covers) = store.get_summary("default").await.unwrap().unwrap();
        assert_eq!(summary, "用户问了天气");
        assert_eq!(covers, 3);

        // 再 UPSERT（更新）
        store
            .upsert_summary("default", "用户问了天气和你好", 3)
            .await
            .unwrap();
        let (summary2, _) = store.get_summary("default").await.unwrap().unwrap();
        assert_eq!(summary2, "用户问了天气和你好");

        // 事实表（只写不读）
        store
            .insert_fact("default", Some("preference"), "用户喜欢晴天")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn store_isolates_sessions() {
        let store = MemoryStore::open_in_memory().await.unwrap();
        store
            .insert_turn("session-a", 0, Role::User, "A 的消息")
            .await
            .unwrap();
        store
            .insert_turn("session-b", 0, Role::User, "B 的消息")
            .await
            .unwrap();

        assert_eq!(store.get_turn_count("session-a").await.unwrap(), 1);
        assert_eq!(store.get_turn_count("session-b").await.unwrap(), 1);
        assert_eq!(store.get_turn_count("session-c").await.unwrap(), 0);

        let a_turns = store.get_all_turns("session-a").await.unwrap();
        assert_eq!(a_turns.len(), 1);
        assert_eq!(a_turns[0].text, "A 的消息");
    }
}
