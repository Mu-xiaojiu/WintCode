# Hook Guidelines

> React hooks 使用约定。当前无自定义 hook（小应用），全是内置 hook。

## 内置 hook 用法

- **`useState`**：本地状态（输入框值、busy、paused、processName 等）。见 `App.tsx`、`PerceptionIndicator.tsx`。
- **`useEffect`**：副作用——主要是**订阅 Tauri 事件**，必须在 cleanup 里取消订阅。

## Tauri 事件订阅模式（必背）

```tsx
useEffect(() => {
  const unlisten = listen<PerceptionUpdate>("perception-update", (e) => { /* ... */ });
  return () => { unlisten.then((fn) => fn()); };   // cleanup：组件卸载时取消订阅
}, []);
```

- `listen` 返回 `Promise<UnlistenFn>`；cleanup 里 `.then(fn => fn())` 取消。
- 依赖数组：固定 `[]`（订阅一次）；不要把会变的值漏进去导致重复订阅。
- **显式标注泛型** `listen<T>("event", ...)`，payload 用 `src/types.ts` 的类型，别用 `any`。

## Tauri 命令调用模式

```tsx
async function doSomething() {
  try {
    await invoke("command_name", { arg: value });
  } catch (err) {
    // 失败处理（乐观更新要回滚）
  }
}
```

- 命令调用包在事件处理器里（`onClick={() => void fn()}`、`onSubmit`）。
- 长耗时命令要给 busy 状态（见 `App.tsx::send` 的 `setBusy`）。

## 自定义 hook（未来）

当前没有 `hooks/` 目录。出现重复的状态ful 逻辑（如多处订阅 Tauri 事件、多处对话状态）时再抽 `use<THING>` hook（命名 `use*`）。roadmap 提到 `useTauriEvent`、`useChat`（见 `docs/architecture.md`）——有真实复用时再建，别提前。

## 常见错误

- **cleanup 漏掉**：`listen` 没 unlisten → 组件卸载后还在收事件（泄漏/报错）。
- **依赖数组错**：`listen` 在 `useEffect` 里但依赖写了会变的值 → 重复订阅。

## 示例

- 事件订阅 + cleanup：`src/components/PerceptionIndicator.tsx`
- 命令调用 + busy + 流式 Channel：`src/App.tsx::send`
