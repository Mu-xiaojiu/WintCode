//! Pi RPC 的 JSONL 读写客户端（对应 design 3.2 + 3.3）。
//!
//! ## 关键 AC：按字节 `\n`（0x0A）分帧
//!
//! 官方 JSONL 协议要求严格按 `\n` 分隔记录。**不能用任何会把 U+2028（0xE2 80 A8）/ U+2029
//!（0xE2 80 A9）也当分隔符的方法**（Node 的 `readline` 就是这么做的，见 research 踩坑）——
//! delta 文本里可能合法包含这两个字符（JSON 字符串值内），错切会导致 JSON 解析失败。
//!
//! `JsonlFramer` 只在 `0x0A` 处切。由于 UTF-8 是自同步的（多字节序列的字节都 >= 0x80，
//! 绝不会出现 0x0A），按 0x0A 切永远落在 UTF-8 字符边界上，UTF-8 安全性天然成立。

use crate::error::Result;
use crate::pi_bridge::protocol::{parse_line, OutMsg, RpcEvent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

/// 字节缓冲式 JSONL 分帧器：仅在 `0x0A` 处切出一条记录，再去掉尾部 `\r`。
///
/// 独立可单测（见下方测试，含 U+2028 / U+2029 关键用例）。
pub struct JsonlFramer {
    buf: Vec<u8>,
}

impl JsonlFramer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// 追加一段字节（可能跨 chunk 的不完整行会留在 buf 里，下次拼齐）。
    pub fn push(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
    }

    /// 弹出所有完整行（按 `0x0A` 切），去掉每行尾部的 `\r`；剩余不完整字节留在 buf。
    pub fn next_lines(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
            // 取出 [..=i]（含 \n），从 buf 移除。
            let mut taken: Vec<u8> = self.buf.drain(..=i).collect();
            // 去掉末尾的 \n。
            taken.pop();
            // 去掉末尾的 \r（CRLF 兼容）。
            if taken.last() == Some(&b'\r') {
                taken.pop();
            }
            // 安全：0x0A 是单字节 ASCII，绝不会落在多字节 UTF-8 序列中间。
            let s = match String::from_utf8(taken) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(target: "pi_bridge::framer", error = %e, "non-utf8 jsonl line, skipping");
                    String::new()
                }
            };
            lines.push(s);
        }
        lines
    }

    /// 返回当前缓冲里尚未形成完整行的剩余字节数（测试辅助）。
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

/// 把一条 `prompt` 命令序列化成 JSONL 行并写入 pi 的 stdin。
pub async fn write_prompt(stdin: &mut ChildStdin, message: &str) -> Result<()> {
    let line = serde_json::to_string(&OutMsg::Prompt {
        message: message.to_string(),
    })?;
    stdin.write_all(line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

/// reader task：从 pi 的 stdout 读字节 → `JsonlFramer` 切行 → `parse_line` →
/// 送入 `sender`。一直读到 EOF（进程退出）才结束。
///
/// 注意：遇到 `RpcEvent::End` / `Error` **不**结束 reader——pi 进程在本任务期间常驻，
/// 本轮对话结束后还要等下一轮 prompt；只有 stdout EOF（进程退出）才结束。
pub async fn run_reader(stdout: ChildStdout, sender: mpsc::Sender<RpcEvent>) {
    let mut stdout = stdout;
    let mut framer = JsonlFramer::new();
    let mut buf = vec![0u8; 8 * 1024];
    loop {
        match stdout.read(&mut buf).await {
            Ok(0) => break, // EOF：pi 进程已关闭 stdout（通常意味着退出）
            Ok(n) => {
                framer.push(&buf[..n]);
                for line in framer.next_lines() {
                    if line.is_empty() {
                        continue;
                    }
                    // 诊断：打印 pi 的每一行原始输出（tracing 初始化后可见，定位协议/失败问题）。
                    tracing::debug!(target: "pi_bridge::raw", line = %line, "pi stdout line");
                    match parse_line(&line) {
                        Ok(Some(ev)) => {
                            // 接收方丢掉（下一轮 prompt 之前 / 进程切换）就停。
                            if sender.send(ev).await.is_err() {
                                return;
                            }
                        }
                        Ok(None) => { /* 已跳过未知事件 */ }
                        Err(e) => {
                            tracing::warn!(
                                target: "pi_bridge::reader",
                                error = %e,
                                line = %line,
                                "failed to parse pi rpc line"
                            );
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!(target: "pi_bridge::reader", error = %e, "stdout read error");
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

    /// **关键 AC**：JSON 字符串值内含 U+2028（LINE SEPARATOR）/ U+2029（PARAGRAPH SEPARATOR）
    /// 时，**不能被切分**。U+2028 = 0xE2 0x80 0xA8，U+2029 = 0xE2 0x80 0xA9——
    /// 都不含 0x0A，按 0x0A 切天然安全。这里显式断言，防止有人误改成 readline 等行为。
    #[test]
    fn unicode_line_separator_in_string_value_not_split() {
        let mut f = JsonlFramer::new();
        // 一条完整 JSON 行，delta 里夹了 U+2028 和 U+2029，行末一个 \n。
        let line = "{\"type\":\"message_update\",\"assistantMessageEvent\":{\"type\":\"text_delta\",\"delta\":\"a\u{2028}b\u{2029}c\"}}\n";
        f.push(line.as_bytes());
        let lines = f.next_lines();
        assert_eq!(
            lines.len(),
            1,
            "the line must stay intact (1 line, not split by U+2028/U+2029)"
        );

        // 验证整条仍能被协议层正确解析成 Delta，且 delta 保留了两个分隔符。
        let ev = parse_line(&lines[0]).unwrap().expect("should parse");
        match ev {
            RpcEvent::Delta(t) => assert_eq!(t, "a\u{2028}b\u{2029}c"),
            other => panic!("expected Delta, got {other:?}"),
        }
    }

    #[test]
    fn split_byte_never_inside_multibyte_sequence() {
        // 再加一个边界：多个 JSON 行 + 中间夹 U+2028（UTF-8: E2 80 A8），确认只按 \n 分帧。
        // 字节串字面量不支持 \u 转义，这里直接写 UTF-8 字节。
        let mut f = JsonlFramer::new();
        f.push(b"{\"n\":1}\n{\"d\":\"x\xE2\x80\xA8y\"}\n{\"n\":3}\n");
        let lines = f.next_lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "{\"n\":1}");
        assert_eq!(lines[1], "{\"d\":\"x\u{2028}y\"}");
        assert_eq!(lines[2], "{\"n\":3}");
    }
}
