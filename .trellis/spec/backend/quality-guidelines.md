# Quality Guidelines

> Rust 后端质量标准。提交前必须过。

## 必须过的门

```bash
cargo test --manifest-path src-tauri/Cargo.toml                  # 非 ignored 全过
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings   # 0 warning
```

- **`cargo test`（不带 `--ignored`）必须全绿**，不触网、不依赖手动操作。
- **live / 集成测试**（需真实环境/网络/手动交互，如 `get_active_window_live`、`foreground_hook_smoke`、`sidecar_live`）一律标 `#[ignore]`，只手动跑。
- **clippy `-D warnings`**：warning 当 error。`#[allow(...)]` 只用于有明确理由（如前瞻占位的 `#[allow(dead_code)]`）。

## 跨层类型同步（无 ts-rs 阶段）

Rust serde 类型和前端 `src/types.ts` **手工对齐**（阶段1-2 没上 ts-rs）。改任何跨 IPC 的序列化类型，**两边都改**：
- `#[serde(tag="kind", rename_all="camelCase")]` → 前端 TS 判别联合（见 `ChatStreamEvent`）。
- `#[serde(rename_all="snake_case")]` 枚举 → 前端字符串联合（见 `Scene`）。
- 命令参数 `on_event` ↔ 前端 `onEvent`（Tauri 自动 snake↔camel）。

## 新外部/平台 API → 先 spike

接新外部依赖或平台 API（新 provider、Win32 子系统、第三方网关）**先写 spike 验证再锁设计**——别等实现期才发现 API 形状对不上。
- 见 `research/spike-active-window.md`、`spike-foreground-hook.md`、`.trellis/tasks/07-16-brain-bridge-gateway/research/gateway-spike.md`。

## 隐私/安全自检

碰敏感数据（凭据、窗口标题、对话内容、截图）的代码，提交前 grep 确认不进日志/不落盘/不跨 IPC 暴露（见 `logging-guidelines.md`、`win32-foreground-hook.md` §5）。

## Review 清单

- [ ] `cargo test` + `cargo clippy -D warnings` 过
- [ ] 跨 IPC 类型两边对齐（如改了 Rust serde 类型，types.ts 同步）
- [ ] 敏感数据不进日志/不落盘（grep 确认）
- [ ] 失败不静默（见 `error-handling.md`）
- [ ] 新外部 API 有 spike 支撑
- [ ] 子系统走门面 + re-export（见 `directory-structure.md`）
