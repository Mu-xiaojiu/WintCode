//! brain_bridge 的 JSONL 读写客户端。
//!
//! `JsonlFramer` 的分帧逻辑与协议内容完全无关——按字节 `\n`（0x0A）切，UTF-8 安全，
//! 兼容 U+2028/U+2029 出现在字符串值内的场景（不能用 Node `readline` 那种会误切的实现，
//! 见 `gateway.mjs` 的对应实现说明）。这部分直接照搬 Pi 时代验证过的实现，未做改动。

use crate::brain_bridge::protocol::{parse_line, ChatMessage, OutMsg, RpcEvent};
use crate::error::Result;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

/// 字节缓冲式 JSONL 分帧器：仅在 `0x0A` 处切出一条记录，再去掉尾部 `\r`。
pub struct JsonlFramer {
    buf: Vec<u8>,
}

impl JsonlFramer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
    }

    /// 弹出所有完整行（按 `0x0A` 切），去掉每行尾部的 `\r`；剩余不完整字节留在 buf。
    pub fn next_lines(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
            let mut taken: Vec<u8> = self.buf.drain(..=i).collect();
            taken.pop(); // 去掉 \n
            if taken.last() == Some(&b'\r') {
                taken.pop(); // 去掉 CRLF 的 \r
            }
            // 安全：0x0A 是单字节 ASCII，绝不会落在多字节 UTF-8 序列中间。
            let s = match String::from_utf8(taken) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(target: "brain_bridge::framer", error = %e, "non-utf8 jsonl line, skipping");
                    String::new()
                }
            };
            lines.push(s);
        }
        lines
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.buf.len()
    }
}

impl Default for JsonlFramer {
    fn default() -> Self {
        Self::new()
    }
}

/// 把一条 `prompt` 命令序列化成 JSONL 行并写入网关的 stdin。
pub async fn write_prompt(stdin: &mut ChildStdin, messages: &[ChatMessage]) -> Result<()> {
    let line = serde_json::to_string(&OutMsg::Prompt {
        messages: messages.to_vec(),
    })?;
    stdin.write_all(line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

/// 把一条 `configure` 命令序列化成 JSONL 行并写入网关的 stdin（热更新，不重启子进程）。
///
/// **不含 apiKey**——密钥变更走 respawn（`sidecar::BrainBridge::force_respawn`），
/// 不走这条消息，见 design.md 「四、」。
pub async fn write_configure(
    stdin: &mut ChildStdin,
    base_url: Option<String>,
    model: Option<String>,
    provider: Option<String>,
) -> Result<()> {
    let line = serde_json::to_string(&OutMsg::Configure {
        base_url,
        model,
        provider,
    })?;
    stdin.write_all(line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

/// reader task：从网关的 stdout 读字节 → `JsonlFramer` 切行 → `parse_line` → 送入 `sender`。
/// 一直读到 EOF（进程退出）才结束。
///
/// 注意：遇到 `RpcEvent::End`/`Error`/`Configured` **不**结束 reader——网关进程在本任务
/// 期间常驻，本轮结束后还要等下一轮 `prompt`；只有 stdout EOF（进程退出）才结束。
pub async fn run_reader(stdout: ChildStdout, sender: mpsc::Sender<RpcEvent>) {
    let mut stdout = stdout;
    let mut framer = JsonlFramer::new();
    let mut buf = vec![0u8; 8 * 1024];
    loop {
        match stdout.read(&mut buf).await {
            Ok(0) => break, // EOF：网关进程已关闭 stdout（通常意味着退出）
            Ok(n) => {
                framer.push(&buf[..n]);
                for line in framer.next_lines() {
                    if line.is_empty() {
                        continue;
                    }
                    tracing::debug!(target: "brain_bridge::raw", line = %line, "gateway stdout line");
                    match parse_line(&line) {
                        Ok(Some(ev)) => {
                            if sender.send(ev).await.is_err() {
                                return; // 接收方丢掉（下一轮 prompt 之前 / 进程切换）就停
                            }
                        }
                        Ok(None) => { /* 已跳过未知事件 */ }
                        Err(e) => {
                            tracing::warn!(
                                target: "brain_bridge::reader",
                                error = %e,
                                line = %line,
                                "failed to parse gateway jsonl line"
                            );
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!(target: "brain_bridge::reader", error = %e, "stdout read error");
                break;
            }
        }
    }
    // sender 在函数结束时 drop → 接收方 recv() 返回 None，即"流结束 / 进程退出"信号。
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_lines_in_one_chunk() {
        let mut f = JsonlFramer::new();
        f.push(b"{\"a\":1}\n{\"b\":2}\n{\"c\":3}\n");
        let lines = f.next_lines();
        assert_eq!(lines, vec!["{\"a\":1}", "{\"b\":2}", "{\"c\":3}"]);
        assert_eq!(f.pending_len(), 0);
    }

    #[test]
    fn incomplete_line_stays_in_buf_until_completed() {
        let mut f = JsonlFramer::new();
        f.push(b"{\"a\":");
        assert!(f.next_lines().is_empty(), "no complete line yet");
        f.push(b"1}\n");
        let lines = f.next_lines();
        assert_eq!(lines, vec!["{\"a\":1}"]);
    }

    #[test]
    fn cross_chunk_line_assembles_correctly() {
        let mut f = JsonlFramer::new();
        f.push(b"hello ");
        assert!(f.next_lines().is_empty());
        f.push(b"world\n");
        assert_eq!(f.next_lines(), vec!["hello world"]);
    }

    #[test]
    fn strips_trailing_cr_from_crlf() {
        let mut f = JsonlFramer::new();
        f.push(b"{\"x\":1}\r\n{\"y\":2}\r\n");
        assert_eq!(f.next_lines(), vec!["{\"x\":1}", "{\"y\":2}"]);
    }

    /// 同 Pi 时代的关键 AC：JSON 字符串值内含 U+2028/U+2029 时不能被切分。
    #[test]
    fn unicode_line_separator_in_string_value_not_split() {
        let mut f = JsonlFramer::new();
        let line = "{\"type\":\"delta\",\"text\":\"a\u{2028}b\u{2029}c\"}\n";
        f.push(line.as_bytes());
        let lines = f.next_lines();
        assert_eq!(
            lines.len(),
            1,
            "the line must stay intact (1 line, not split by U+2028/U+2029)"
        );
        let ev = parse_line(&lines[0]).unwrap().expect("should parse");
        match ev {
            RpcEvent::Delta(t) => assert_eq!(t, "a\u{2028}b\u{2029}c"),
            other => panic!("expected Delta, got {other:?}"),
        }
    }

    #[test]
    fn split_byte_never_inside_multibyte_sequence() {
        let mut f = JsonlFramer::new();
        f.push(b"{\"n\":1}\n{\"d\":\"x\xE2\x80\xA8y\"}\n{\"n\":3}\n");
        let lines = f.next_lines();
        assert_eq!(lines.len(), 3);
    }
}
