# Directory Structure

> React + TypeScript 前端组织。当前小（阶段1-2），随模块化扩展。

## 目录布局

```
src/
├── main.tsx                # 入口（createRoot render <App/>）
├── App.tsx                 # 根组件（组装页面 + 接入各功能组件）
├── App.css                 # 全局/根样式 + 各组件样式（当前合并在此）
├── types.ts                # Rust↔前端手工对齐的类型（ChatStreamEvent / Scene / PerceptionUpdate）
├── vite-env.d.ts
├── components/             # 可复用/功能组件（一个组件一个文件）
│   └── PerceptionIndicator.tsx
└── assets/                 # 静态资源（svg 等）
```

## 约定

- **功能组件放 `components/`**，一个组件一个文件（`PerceptionIndicator.tsx`）。根级特殊组件（`App`）可留 `src/`。
- **跨 Rust/前端共享类型集中在 `types.ts`**（无 ts-rs 阶段，手工对齐，见 `type-safety.md`）。
- 当前样式合并写在 `App.css`；组件多了再拆 `components/<X>.css` 或 CSS Modules（未定，别提前建）。
- **不预设目录**（pages/、hooks/、store/ 当前没有，别为"看起来完整"建空目录；有真实内容时再建）。

## 命名

- 组件文件：`PascalCase.tsx`（`PerceptionIndicator.tsx`），与组件名一致。
- 一般模块：`kebab-case` 或 `camelCase`。

## 扩展点（roadmap）

阶段3+ 会引入：`pages/`（ChatPage/SettingsPage）、`hooks/`（useTauriEvent、useChat）、`store/`（zustand chatStore）。见 `docs/architecture.md` 三、目录结构。届时按真实需要建，不提前。

## 示例

- 功能组件 + Tauri 事件订阅：`src/components/PerceptionIndicator.tsx`
- 根组件组装 + Tauri 命令调用：`src/App.tsx`
- 跨层类型集中定义：`src/types.ts`
