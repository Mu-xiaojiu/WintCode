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
| [Pi RPC Protocol](./pi-rpc-protocol.md) | JSONL \n 分帧、事件解析/错误冒泡、`--no-tools` 网关 gotcha | ✅ Filled |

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
