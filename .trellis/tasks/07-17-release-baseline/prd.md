# 发布基线：Brain sidecar 自包含打包 + 启动诊断 + CI

## 背景

当前 BrainBridge 直接执行系统 `node`，并默认读取开发目录中的 `gateway.mjs`。开发环境可以运行，但安装包没有配置网关资源或外部二进制，用户机器还必须自行安装 Node.js 与依赖。

## Goal

构建一个自包含的 Windows 安装包，使 AIHelper 在没有预装 Node.js、没有源码目录的环境中仍能启动 Brain 网关并完成流式聊天。

## Non-Goals

- 本任务不接入语音、视觉理解或 Live2D 渲染。
- 本任务不扩展 Anthropic/Google 原生协议。
- 本任务不重写 Brain JSONL 业务协议，除非启动自检确实需要最小 health 消息。

## Acceptance Criteria

- [ ] Brain 网关被构建为目标平台 sidecar 二进制。
- [ ] Tauri 安装包包含正确 target triple 的 sidecar。
- [ ] 用户机器不需要安装 Node.js。
- [ ] 开发模式仍支持快速运行与调试 gateway.mjs。
- [ ] sidecar 缺失、启动失败、配置缺失、鉴权失败能被区分并展示。
- [ ] 在干净 Windows 环境完成至少一次 Delta + Done 流式聊天。
- [ ] 应用退出后无残留 Brain sidecar。
- [ ] CI 运行前端 build、Rust test、严格 Clippy 和 sidecar build。

## 提交

本任务严格两个提交：代码/测试一个，文档/验收记录一个。
