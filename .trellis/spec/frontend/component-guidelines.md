# Component Guidelines

> React 19 + TypeScript 组件约定。

## 组件结构

- **函数组件 + hooks**，不用 class。
- 文件结构：`import` → 类型/常量 → 组件函数 → `export default`（或具名 export）。见 `PerceptionIndicator.tsx`、`App.tsx`。
- 一个文件一个组件（顶层组件），小私有子组件可同文件。

## Props

- 用 TypeScript 接口定义 props；当前组件 props 少（`App` 无 props，`PerceptionIndicator` 无 props）。有 props 时 `interface XProps { ... }`。
- 不滥用 `any`（见 `type-safety.md`）。

## Tauri 集成（前端的核心模式）

- **调 Rust 命令**：`invoke("<cmd>", { args })` from `@tauri-apps/api/core`。参数名 camelCase，Rust 侧 snake_case 自动转换（`onEvent` ↔ `on_event`）。见 `App.tsx`（`invoke("send_chat_message", {...})`）、`PerceptionIndicator.tsx`（`invoke("set_perception_paused", {...})`）。
- **流式**：用 `Channel<T>`（点对点无损），`new Channel<ChatStreamEvent>()` + `ch.onmessage`。见 `App.tsx`。
- **事件订阅**：`listen<T>("event-name", cb)` from `@tauri-apps/api/event`，在 `useEffect` 里 + cleanup。见 `PerceptionIndicator.tsx`。

## 样式

- 当前 CSS 类名（`className`）+ `App.css`。BEM-ish 前缀（`perception-bar`、`perception-dot`）。
- 状态用 data 属性驱动样式：`<span data-paused={paused} data-blocked={blocked} />`。

## 可访问性

- 交互控件加 aria：toggle 按钮加 `aria-pressed`（见 `PerceptionIndicator.tsx` 的暂停按钮）。
- `<button type="button">` 显式 type（避免表单误提交）。

## 常见错误

- **乐观翻转忘记回退**：`invoke` 失败要回滚本地状态（见 `PerceptionIndicator.tsx::togglePaused` 的 catch 回退）。
- **UI 本地状态从事件流回灌导致竞态**：见 `state-management.md`（paused 教训）。

## 示例

- Tauri 命令 + 流式 Channel：`src/App.tsx::send`
- 事件订阅 + 暂停按钮 + aria：`src/components/PerceptionIndicator.tsx`
