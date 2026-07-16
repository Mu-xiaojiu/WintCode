# State Management

> 当前用 React 内置 `useState`，**无全局状态库**（无 zustand/redux）。应用小。

## 状态分类（当前）

| 类别 | 方式 | 例 |
|---|---|---|
| 本地 UI 状态 | `useState`（组件内） | 输入框值、busy、paused、processName、scene |
| 跨 IPC 的"源真值" | Rust 侧（AppState / EventBus），前端订阅事件 | 感知状态（`perception-update`）、对话流（Channel） |

## 关键规则：UI 本地状态别从事件流回灌

**踩过的坑**（阶段2 live 调试）：暂停按钮是前端唯一 toggler 的状态（`paused`），如果既本地乐观翻转、又从 `perception-update` 载荷 `setPaused(p.paused)` 回灌，会**竞态**——

点按钮 → 应用获焦 → Rust hook 触发 perception-update{paused: 旧 false}（invoke 还没跑完）→ 覆盖前端刚设的 true → 显示"没暂停"，要点两次。

**规则**：**前端按钮是唯一 toggler 的状态，只在本地维护，不从事件流回灌**。Rust 侧（`AppState.paused`）由命令维护给后端任务读，但不进 perception 载荷。二者经 按钮→invoke→AtomicBool 保持一致。

详见 `backend/win32-foreground-hook.md` §4（含 2026-07-15 复发排查记录：以后再遇到"要点两次"，先 grep 确认 `paused` 有没有被后续改动带回事件载荷，别先怀疑 WebView/浏览器内核）。

## 何时升级全局状态

当前不需要。出现以下情况时引入 zustand（`docs/architecture.md` 规划的状态库）：
- 多个不相邻组件共享同一状态（如对话历史要在 ChatPage + 侧栏 + 指示器都用）。
- 状态逻辑复杂到用 prop drilling / Context 不划算。

引入时建 `src/store/`，每个 store 一个文件（如 `chatStore.ts`）。**有真实跨组件状态再建，别提前。**

## 服务端状态

无传统后端（Tauri 命令即"后端"）。对话/感知数据走 Tauri 命令 + 事件流，不用 React Query/SWR。

## 常见错误

- 从事件载荷回灌 UI 本地状态 → 竞态（见上）。
- 不必要的全局状态（小应用过度工程化）。

## 示例

- 本地状态 + 乐观更新 + 失败回滚：`src/components/PerceptionIndicator.tsx::togglePaused`
- busy 状态 + 流式：`src/App.tsx::send`
