//! Pi RPC JSONL 消息类型（对应 design 3.3）。
//!
//! 协议依据：`pi --mode rpc` 实测（见
//! `archive/2026-07/07-07-arch-review-hw-advice/research/pi-glm-integration.md`）。
//!
//! 出向（Rust → pi）：`{"type":"prompt","message":"..."}`
//! 入向（pi → Rust）：
//!   - `{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"..."}}`
//!   - `{"type":"agent_end"}`
//!   - `{"type":"response","success":bool,"error":string?}`
//!
//! 前向兼容策略：未知的 `type` / 未知的事件子类型**不报错、跳过**（log 一条 debug），
//! 保证 pi 后续加字段 / 加事件不会让客户端解析失败。

use serde::{Deserialize, Serialize};

/// 对外的 RPC 事件（pi → Rust 的入向消息归一化后的产物）。
///
/// 消费方（`rpc_client` / `commands`）只关心这三种语义：
///   - `Delta`：助手回复的文本增量（流式）
///   - `End`：本轮对话正常结束（`agent_end`）
///   - `Error`：出错（`response success=false` 等）
#[derive(Debug, Clone)]
pub enum RpcEvent {
    Delta(String),
    End,
    Error(String),
}

/// 出向消息（Rust → pi）。
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutMsg {
    /// 发送一轮对话。pi 会流式回 `message_update(text_delta)`，最后 `agent_end`。
    Prompt { message: String },
}

/// `message_update` 内层 `assistantMessageEvent` 的已知子类型。
///
/// Phase 1 只关心 `text_delta`；其余子类型（reasoning / tool 调用等）跳过即可。
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssistantMessageEvent {
    /// 文本增量。
    TextDelta { delta: String },
}

/// `response` 消息：pi 对命令的确认 / 失败。
#[derive(Debug, Deserialize)]
pub struct ResponseMsg {
    pub success: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// 把一行 JSON 解析成对外的 `RpcEvent`（或 `None` 表示"可忽略 / 已跳过"）。
///
/// 采用"先解析成 `Value` 再按 `type` 分发"的策略，是为了：
///   1. 对**未知 `type`** 友好——直接跳过而不是触发 serde 的 unknown variant 报错；
///   2. 对**已知 `type` 的未知子类型**（如 message_update 的 reasoning）同样跳过。
///
/// 任何解析失败都用 `Result` 上抛，由调用侧决定 log warn 还是 abort。
pub fn parse_line(line: &str) -> Result<Option<RpcEvent>, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(line)?;
    Ok(match value.get("type").and_then(|v| v.as_str()) {
        Some("message_update") => parse_message_update(&value)?,
        Some("message_end") => parse_assistant_error(&value)?,
        Some("agent_end") => Some(RpcEvent::End),
        Some("response") => parse_response(&value)?,
        Some(other) => {
            tracing::debug!(
                target: "pi_bridge::protocol",
                "unknown pi rpc message type `{}`, skipping",
                other
            );
            None
        }
        None => None,
    })
}

fn parse_message_update(value: &serde_json::Value) -> Result<Option<RpcEvent>, serde_json::Error> {
    let Some(evt) = value.get("assistantMessageEvent") else {
        return Ok(None);
    };
    let sub = evt.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match sub {
        "text_delta" => {
            // 用 typed 反序列化做一次 round-trip 校验，同时拿到 delta。
            let typed: AssistantMessageEvent = serde_json::from_value(evt.clone())?;
            let AssistantMessageEvent::TextDelta { delta } = typed;
            Ok(Some(RpcEvent::Delta(delta)))
        }
        _ => {
            tracing::debug!(
                target: "pi_bridge::protocol",
                sub,
                "unknown assistantMessageEvent type, skipping"
            );
            Ok(None)
        }
    }
}

/// `message_end`：若助手消息以错误结束（`stopReason=="error"`），把 `errorMessage` 作为
/// `RpcEvent::Error` 上抛——否则模型调用失败会被静默吞掉（用户只看到空回复）。
/// 成功的 `message_end`（含用户消息、`stopReason=="stop"` 等）返回 `None`。
///
/// 对应 architecture-reliability.md 2.1a「失败要有明确、及时的用户可见反馈，不能静默」。
fn parse_assistant_error(value: &serde_json::Value) -> Result<Option<RpcEvent>, serde_json::Error> {
    let Some(msg) = value.get("message") else {
        return Ok(None);
    };
    let stop_reason = msg.get("stopReason").and_then(|v| v.as_str());
    if stop_reason == Some("error") {
        let detail = msg
            .get("errorMessage")
            .and_then(|v| v.as_str())
            .unwrap_or("pi assistant message ended with error (no detail)");
        return Ok(Some(RpcEvent::Error(detail.to_string())));
    }
    Ok(None)
}

fn parse_response(value: &serde_json::Value) -> Result<Option<RpcEvent>, serde_json::Error> {
    let resp: ResponseMsg = serde_json::from_value(value.clone())?;
    if resp.success {
        Ok(None)
    } else {
        Ok(Some(RpcEvent::Error(
            resp.error
                .unwrap_or_else(|| "pi command failed".to_string()),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_serializes_to_jsonl_line() {
        let msg = OutMsg::Prompt {
            message: "你好".into(),
        };
        let s = serde_json::to_string(&msg).unwrap();
        assert_eq!(s, r#"{"type":"prompt","message":"你好"}"#);
    }

    #[test]
    fn parses_text_delta() {
        // 真实 pi 输出（spike 实测）。
        let line = r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"你"}}"#;
        let ev = parse_line(line).unwrap().expect("should produce an event");
        match ev {
            RpcEvent::Delta(t) => assert_eq!(t, "你"),
            other => panic!("expected Delta, got {other:?}"),
        }
    }

    #[test]
    fn parses_agent_end() {
        let line = r#"{"type":"agent_end"}"#;
        let ev = parse_line(line).unwrap().expect("should produce End");
        assert!(matches!(ev, RpcEvent::End));
    }

    #[test]
    fn parses_failed_response() {
        let line = r#"{"type":"response","success":false,"error":"boom"}"#;
        let ev = parse_line(line).unwrap().expect("should produce Error");
        match ev {
            RpcEvent::Error(m) => assert_eq!(m, "boom"),
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn parses_successful_response_as_no_event() {
        let line = r#"{"type":"response","success":true}"#;
        assert!(parse_line(line).unwrap().is_none());
    }

    #[test]
    fn unknown_type_is_skipped_not_error() {
        let line = r#"{"type":"some_future_event","payload":123}"#;
        assert!(parse_line(line).unwrap().is_none());
    }

    #[test]
    fn unknown_assistant_message_subevent_is_skipped() {
        let line = r#"{"type":"message_update","assistantMessageEvent":{"type":"reasoning","text":"..."}}"#;
        assert!(parse_line(line).unwrap().is_none());
    }

    #[test]
    fn text_delta_with_extra_fields_still_parses() {
        // pi 后续加字段（flatten rest）也能解析。
        let line = r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"hi"},"extra":"ignored","seq":7}"#;
        let ev = parse_line(line).unwrap().expect("should produce Delta");
        assert!(matches!(ev, RpcEvent::Delta(t) if t == "hi"));
    }

    #[test]
    fn message_end_with_error_surfaces_as_error() {
        // 真实 pi 输出：GLM 网关 422 时，pi 把错误放在 message_end.message 里。
        let line = r#"{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"422: bad_response_status_code"}}"#;
        let ev = parse_line(line).unwrap().expect("should produce Error");
        match &ev {
            RpcEvent::Error(m) => assert!(m.contains("422"), "error msg was: {m}"),
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn message_end_success_produces_no_event() {
        // 正常结束（stop）不该冒泡成 Error。
        let line = r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"hi"}],"stopReason":"stop"}}"#;
        assert!(parse_line(line).unwrap().is_none());
    }
}
