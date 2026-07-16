# Type Safety

> TypeScript strict。跨 Rust/前端类型**手工对齐**（阶段1-2 无 ts-rs）。

## 类型组织

- **跨 IPC 类型集中在 `src/types.ts`**：Rust 序列化输出的、前端要消费的类型（`ChatStreamEvent`、`Scene`、`PerceptionUpdate`）。
- 组件内部/props 类型可就地定义（`interface XProps`）。
- `src/types.ts` 顶部注释标了"Rust 端是权威定义；改这里时务必同步改 Rust"。

## Rust ↔ TS 对齐规则

| Rust serde | TypeScript |
|---|---|
| `#[serde(tag="kind", rename_all="camelCase")]` enum | 判别联合 `{ kind: "delta"; ... } \| ...` |
| `#[serde(rename_all="snake_case")]` enum | 字符串联合 `"coding" \| "browsing" \| ...` |
| `#[serde(rename_all="camelCase")]` struct | interface，字段 camelCase |
| `struct { field_name }`（无 rename） | `fieldName`（Rust 默认 snake → 需 `rename_all="camelCase"` 才对齐） |

**改任何跨 IPC 的 Rust 序列化类型 → 同步改 `src/types.ts`**（见 `backend/quality-guidelines.md` 跨层同步）。

例：`ChatStreamEvent`（Rust `commands.rs` ↔ TS `types.ts`）、`Scene`（Rust `event_bus.rs` ↔ TS `types.ts`）、`PerceptionUpdate`（Rust `PerceptionUpdatePayload` ↔ TS）。

## Tauri 调用的泛型标注

- `listen<PerceptionUpdate>("event", ...)`——显式泛型，别让 payload 是 `unknown`/`any`。
- `new Channel<ChatStreamEvent>()`——同上。

## 验证

- `pnpm build`（= `tsc && vite build`）必须过——strict 类型，tsc 报错即失败。
- 改完类型跑 `pnpm build` 确认。

## 禁止

- **`any`**：跨 IPC 载荷不用 `any`，用 `src/types.ts` 的具体类型。
- **`as` 强制断言**除非有明确理由（如解析确定结构的外部数据）；优先类型守卫/泛型。
- 编造类型：Rust 没有的字段别加进 TS（保持两边一致）。

## 示例

- 跨层类型集中 + 注释提醒同步：`src/types.ts`
- 判别联合对齐：`ChatStreamEvent`
- 枚举对齐：`Scene`
