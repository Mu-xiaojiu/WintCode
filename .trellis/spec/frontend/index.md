# Frontend Development Guidelines

> Best practices for frontend development in this project.

---

## Overview

This directory contains guidelines for frontend development. Fill in each file with your project's specific conventions.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | src/ 布局、组件放 components/、类型集中 types.ts | ✅ Filled |
| [Component Guidelines](./component-guidelines.md) | 函数组件、Tauri invoke/Channel/listen、aria | ✅ Filled |
| [Hook Guidelines](./hook-guidelines.md) | useState/useEffect、Tauri 订阅 cleanup 模式 | ✅ Filled |
| [State Management](./state-management.md) | useState 无全局库；UI 本地状态别从事件流回灌（竞态教训） | ✅ Filled |
| [Quality Guidelines](./quality-guidelines.md) | pnpm build 过、跨层类型同步、review 清单 | ✅ Filled |
| [Type Safety](./type-safety.md) | strict、types.ts 手工对齐 Rust serde、无 any | ✅ Filled |

---

## How to Fill These Guidelines

For each guideline file:

1. Document your project's **actual conventions** (not ideals)
2. Include **code examples** from your codebase
3. List **forbidden patterns** and why
4. Add **common mistakes** your team has made

The goal is to help AI assistants and new team members understand how YOUR project works.

---

**Language**: All documentation should be written in **English**.
