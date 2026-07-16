# Quality Guidelines

> 前端质量标准。提交前必须过。

## 必须过的门

```bash
pnpm build      # = tsc && vite build，strict 类型检查 + 构建
```

- **tsc 报错即失败**（strict 模式）。
- 当前无前端 lint 配置（无 ESLint）；类型检查是主要质量门。引入 ESLint 时再补。

## 必做

- **跨 IPC 类型两边对齐**：改 Rust serde 类型 → 同步 `src/types.ts`（见 `type-safety.md`）。改完跑 `pnpm build`。
- **Tauri 事件订阅配 cleanup**：`useEffect` 里 `listen` 必须返回 unlisten cleanup（见 `hook-guidelines.md`）。
- **乐观更新要回滚**：`invoke` 失败 catch 里回滚本地状态（见 `PerceptionIndicator.tsx::togglePaused`）。
- **交互控件 a11y**：toggle 按钮 `aria-pressed`，`<button type="button">`。

## 禁止

- `any`（跨 IPC 载荷尤其）——见 `type-safety.md`。
- 从事件流回灌 UI 本地状态（竞态）——见 `state-management.md`。
- 漏 cleanup 的订阅（泄漏）。
- 为"看起来完整"建空目录/空组件（pages/、hooks/、store/ 当前没有，有真实内容再建）。

## Review 清单

- [ ] `pnpm build` 过（tsc strict）
- [ ] 改了 Rust serde 类型 → `src/types.ts` 同步
- [ ] 事件订阅有 cleanup
- [ ] 乐观更新有失败回滚
- [ ] 无 `any`（跨 IPC 载荷用具体类型）
- [ ] toggle 按钮有 `aria-pressed`
- [ ] UI 本地状态没从事件流回灌

## 示例

- 类型对齐：`src/types.ts`
- 订阅 cleanup + 乐观更新回滚 + a11y：`src/components/PerceptionIndicator.tsx`
