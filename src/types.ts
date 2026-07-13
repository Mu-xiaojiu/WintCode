// Rust↔前端手工对齐的类型（Phase 1 不上 ts-rs）。
//
// 与 `src-tauri/src/commands.rs` 的 `ChatStreamEvent` 对齐：
//   - serde tag = `kind`，camelCase → {"kind":"delta","text":"..."} / {"kind":"done"} / {"kind":"error",...}
//   - Rust 端是权威定义；改这里时务必同步改 Rust。

export type ChatStreamEvent =
  | { kind: "delta"; text: string }
  | { kind: "done" }
  | { kind: "error"; message: string };
