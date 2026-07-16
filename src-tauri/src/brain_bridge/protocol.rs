//! brain_bridge 自定义 JSONL 消息类型（对应 design.md 「三、协议设计」）。
//!
//! 消息格式自定义（网关脚本自己写的，不迁就任何第三方 agent 的私有事件命名）。
//! 沿用了两条经验：
//!   1. JSONL 分帧只按字节 `\n` 切（见 `rpc_client::JsonlFramer`）。
//!   2. 未知 `type` 一律跳过、不报错（前向兼容，网关加字段/加事件不破坏客户端）。
//!
//! 出向（Rust → 网关）：`{"type":"prompt","messages":[...]}` / `{"type":"configure",...}`
//! 入向（网关 → Rust）：`{"type":"delta","text":"..."}` / `{"type":"end"}` /
//!   `{"type":"error","message":"...","statusCode":401,"retryable":false}` /
//!   `{"type":"configured"}`

use serde::{Deserialize, Serialize};

/// 对话角色（对应 gateway.mjs 的 `role: "system"|"user"|"assistant"`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

/// 一条对话消息（已经拼好的上下文条目）。
///
/// **记忆子系统（`07-16-memory-subsystem-mvp`）负责组装 `Vec<ChatMessage>`**——
/// 滑动窗口原文 + 摘要都通过这个类型传给 brain_bridge，本模块不关心这些消息从哪来，
/// 只负责序列化成 JSONL 发给网关。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub text: String,
}

impl ChatMessage {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            text: text.into(),
        }
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            text: text.into(),
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            text: text.into(),
        }
    }
}

/// 出向消息（Rust → 网关）。
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutMsg {
    /// 发一轮对话。网关会流式回 `delta` × N，最后 `end`。
    Prompt { messages: Vec<ChatMessage> },
    /// 热更新非敏感配置（baseUrl/model/provider）。字段为 `None` 表示"这次不改这项"。
    /// **不含 apiKey**——密钥变更走 respawn，不走这条消息（design.md 四、）。
    Configure {
        #[serde(rename = "baseUrl", skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
    },
}

/// 对外的 RPC 事件（网关 → Rust 的入向消息归一化后的产物）。
///
/// `Delta`/`End`/`Error` 三种是消费方关心的语义，`commands.rs` 据此分发；
/// 额外加一个 `Configured` 供诊断/未来扩展用——
/// **消费方（`sidecar::send_prompt` 的转发循环）应忽略 `Configured`，不转发给外部调用者**，
/// 因为它可能与某一轮 prompt 的时序交错到达（`configure` 消息不走 prompt 的序列化锁，
/// 见 `sidecar.rs` 的说明），转发出去会让外部调用者收到一个它不认识的事件类型。
#[derive(Debug, Clone)]
pub enum RpcEvent {
    Delta(String),
    End,
    Error(String),
    Configured,
}

/// 把一行 JSON 解析成对外的 `RpcEvent`（或 `None` 表示"可忽略 / 已跳过"）。
///
/// 协议本身比 Pi 时代简单（没有嵌套子事件），但沿用同样的"先转 Value 再按 type 分发、
/// 未知类型跳过"策略，保证网关脚本以后加字段/加事件不会让 Rust 端解析失败。
pub fn parse_line(line: &str) -> Result<Option<RpcEvent>, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(line)?;
    Ok(match value.get("type").and_then(|v| v.as_str()) {
        Some("delta") => {
            let text = value
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            Some(RpcEvent::Delta(text))
        }
        Some("end") => Some(RpcEvent::End),
        Some("configured") => Some(RpcEvent::Configured),
        Some("error") => {
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown gateway error")
                .to_string();
            // statusCode/retryable 是 APICallError 实测带的字段（见
            // research/gateway-spike.md 「三、」），拼进消息文本供日志/UI 展示；
            // 不做单独的结构化字段，保持 RpcEvent::Error(String) 与 Pi 时代同构。
            let status = value.get("statusCode").and_then(|v| v.as_i64());
            let retryable = value.get("retryable").and_then(|v| v.as_bool());
            let full = match (status, retryable) {
                (Some(s), Some(r)) => format!("{message} (statusCode={s}, retryable={r})"),
                (Some(s), None) => format!("{message} (statusCode={s})"),
                _ => message,
            };
            Some(RpcEvent::Error(full))
        }
        Some(other) => {
            tracing::debug!(
                target: "brain_bridge::protocol",
                "unknown gateway message type `{}`, skipping",
                other
            );
            None
        }
        None => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_serializes_to_jsonl_line() {
        let msg = OutMsg::Prompt {
            messages: vec![ChatMessage::user("你好")],
        };
        let s = serde_json::to_string(&msg).unwrap();
        assert_eq!(
            s,
            r#"{"type":"prompt","messages":[{"role":"user","text":"你好"}]}"#
        );
    }

    #[test]
    fn configure_omits_none_fields() {
        let msg = OutMsg::Configure {
            base_url: Some("http://x/v1".into()),
            model: None,
            provider: None,
        };
        let s = serde_json::to_string(&msg).unwrap();
        assert_eq!(s, r#"{"type":"configure","baseUrl":"http://x/v1"}"#);
    }

    #[test]
    fn parses_delta() {
        let line = r#"{"type":"delta","text":"你"}"#;
        let ev = parse_line(line).unwrap().expect("should produce an event");
        match ev {
            RpcEvent::Delta(t) => assert_eq!(t, "你"),
            other => panic!("expected Delta, got {other:?}"),
        }
    }

    #[test]
    fn parses_end() {
        let line = r#"{"type":"end"}"#;
        let ev = parse_line(line).unwrap().expect("should produce End");
        assert!(matches!(ev, RpcEvent::End));
    }

    #[test]
    fn parses_configured() {
        let line = r#"{"type":"configured"}"#;
        let ev = parse_line(line).unwrap().expect("should produce Configured");
        assert!(matches!(ev, RpcEvent::Configured));
    }

    #[test]
    fn parses_error_with_status_and_retryable() {
        let line = r#"{"type":"error","message":"unauthorized","statusCode":401,"retryable":false}"#;
        let ev = parse_line(line).unwrap().expect("should produce Error");
        match ev {
            RpcEvent::Error(m) => {
                assert!(m.contains("unauthorized"));
                assert!(m.contains("401"));
                assert!(m.contains("false"));
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn parses_error_without_status_fields() {
        let line = r#"{"type":"error","message":"baseUrl 未配置"}"#;
        let ev = parse_line(line).unwrap().expect("should produce Error");
        match ev {
            RpcEvent::Error(m) => assert_eq!(m, "baseUrl 未配置"),
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn unknown_type_is_skipped_not_error() {
        let line = r#"{"type":"some_future_event","payload":123}"#;
        assert!(parse_line(line).unwrap().is_none());
    }

    #[test]
    fn invalid_json_is_error() {
        let line = "not json at all";
        assert!(parse_line(line).is_err());
    }
}
