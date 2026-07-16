# Backend Development Guidelines

> Best practices for backend development in this project.

---

## Overview

This directory contains guidelines for backend development. Fill in each file with your project's specific conventions.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | 模块布局、子系统=目录+mod.rs 门面、命名 | ✅ Filled |
| [Database Guidelines](./database-guidelines.md) | 当前无 DB（记忆系统阶段5+），记录未来计划 | ✅ Filled (N/A yet) |
| [Error Handling](./error-handling.md) | AppError(thiserror)、热路径 log+skip、失败不静默 | ✅ Filled |
| [Quality Guidelines](./quality-guidelines.md) | cargo test/clippy -D warnings、跨层类型同步、新 API 先 spike | ✅ Filled |
| [Logging Guidelines](./logging-guidelines.md) | tracing 结构化字段、绝不打凭据/标题/exe | ✅ Filled |
| [Brain Bridge RPC Protocol](./brain-rpc-protocol.md) | JSONL \n 分帧、事件解析/错误冒泡、网关子进程生命周期、keyring 凭据安全 | ✅ Filled |
| [Win32 Foreground Hook](./win32-foreground-hook.md) | windows crate 调 Win32（活动窗口+SetWinEventHook）、hook 线程模型、paused 竞态教训、隐私 | ✅ Filled |
| [Screen Capture + Perception](./screen-capture-perception.md) | xcap 截图（hwnd 匹配）+ 自实现 aHash 变化检测、单测退化坑、隐私、跨层 camelCase 约定 | ✅ Filled |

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
