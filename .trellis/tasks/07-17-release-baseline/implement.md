# Implement — 发布基线

## 阶段 1：Sidecar Spike

- [ ] 将 gateway 依赖打成单入口文件。
- [ ] 验证候选可执行打包方案支持 ESM、stdin/stdout 和流式网络请求。
- [ ] 记录产物大小、启动时间、签名兼容性和失败原因。
- [ ] 选定唯一方案，删除失败候选的临时代码。

## 阶段 2：构建脚本

- [ ] 增加确定性 sidecar build 命令。
- [ ] 自动获取 target triple 并生成 Tauri 约定文件名。
- [ ] sidecar 缺失时让构建立即失败。

## 阶段 3：BrainBridge 启动抽象

- [ ] 保留开发模式 `node gateway.mjs`。
- [ ] 增加打包模式 sidecar 启动。
- [ ] 统一 stdin/stdout、生命周期、退避和 shutdown 行为。
- [ ] 补启动错误分类测试。

## 阶段 4：Tauri Bundle

- [ ] 配置 `bundle.externalBin`。
- [ ] 如使用 shell plugin，按最小权限配置 capability。
- [ ] 生成 Windows 安装包。

## 阶段 5：诊断与 UI

- [ ] 增加网关状态查询。
- [ ] 设置面板展示可操作错误。
- [ ] 不向 UI 暴露 API key、完整路径或敏感响应体。

## 阶段 6：自动化

- [ ] `pnpm build`。
- [ ] `cargo test --lib`。
- [ ] `cargo clippy --lib -- -D warnings`。
- [ ] 构建后的 sidecar JSONL 集成测试。
- [ ] Windows CI bundle smoke。

## 阶段 7：人工验收

- [ ] 在未安装 Node.js 的干净 Windows 环境安装。
- [ ] 配置端点并完成 Delta + Done。
- [ ] 退出后确认无孤儿进程。
- [ ] 逐条核对 PRD AC。

## 提交

- Commit 1：代码、构建脚本、测试和 CI。
- Commit 2：README、架构、任务状态与验收记录。
