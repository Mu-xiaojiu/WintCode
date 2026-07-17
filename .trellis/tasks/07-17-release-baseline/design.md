# Design — 发布基线

## 核心决策

采用 Tauri 2 external binary/sidecar 模型。先把 Node 网关及依赖收敛为单个目标平台可执行文件，再由 Tauri `bundle.externalBin` 打进安装包。

正式实现前做一个短 Spike，对比：

1. Tauri 官方 Node sidecar 示例使用的 JS 可执行打包路线。
2. Node SEA 单文件可执行路线。

选择标准：

- 能处理当前 ESM 与 `ai` / `@ai-sdk/openai-compatible` 依赖。
- 构建可重复。
- Windows 产物可签名。
- 无需携带源码目录和 node_modules。
- stdin/stdout JSONL 行为与当前协议一致。

## 启动模式

`BrainBridge` 对外接口不变，内部区分：

- Development：`node <gateway.mjs>`。
- Bundled：启动 Tauri 打包的 Brain sidecar。

启动方式必须由明确配置/运行环境决定，不允许靠“当前工作目录刚好正确”猜测。

## 构建产物

构建脚本负责：

1. 安装锁定版本的网关依赖。
2. 生成单入口 bundle。
3. 生成 sidecar executable。
4. 获取 Rust target triple。
5. 重命名到 Tauri externalBin 约定路径。
6. 在产物缺失时终止 Tauri build。

## 错误模型

至少区分：

- SidecarMissing
- SpawnFailed
- GatewayExited
- InvalidConfiguration
- AuthenticationFailed
- NetworkFailed

前端只展示可操作信息，详细错误进入 tracing，禁止记录 API key。

## 测试层级

- 单元：sidecar 命令解析、错误映射。
- 集成：启动构建后的 sidecar，发送 JSONL prompt，断言 Delta + End。
- Bundle smoke：生成安装包。
- 干净环境：无 Node.js Windows VM 安装并聊天。
