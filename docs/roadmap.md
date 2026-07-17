# AIHelper 实施路线图

> 基线日期：2026-07-17。排序按“阻塞真实交付的风险”而不是按功能看起来是否酷炫。

## 当前判断

- 开发环境 MVP 核心能力：约 65%
- 可发布完成度：约 35%
- 当前最大阻塞：Brain 网关依赖系统 Node.js 与开发期相对路径，安装包不可自包含运行

## P0：发布基线——下一项立即开始

对应任务：`.trellis/tasks/07-17-release-baseline/`

### 目标

让安装后的 AIHelper 在**没有预装 Node.js、没有源码目录、没有 gateway/node_modules** 的干净 Windows 环境中完成一次真实流式聊天。

### 实施顺序

1. **网关可执行文件 Spike**
   - 先将 `gateway.mjs` 与依赖打包为单入口文件。
   - 对比 Tauri 官方 Node sidecar 路线与 Node SEA；只保留一种可重复构建方案。
   - 产物必须是目标平台二进制，不能把整个 `node_modules` 目录塞进安装包碰运气。

2. **BrainBridge 启动抽象**
   - 开发模式：继续支持 `node gateway.mjs`，方便调试。
   - 打包模式：启动 Tauri bundle 中的 Brain sidecar。
   - 不让业务模块感知两种启动方式，差异只收敛在 `brain_bridge::sidecar`。

3. **Tauri 打包接线**
   - 生成带 target triple 后缀的 sidecar 产物。
   - 配置 `bundle.externalBin`。
   - 增加确定性的构建脚本，构建失败必须立即报错，禁止静默缺 sidecar。

4. **启动诊断与错误呈现**
   - 区分“sidecar 不存在”“进程启动失败”“配置缺失”“鉴权失败”“网络失败”。
   - 设置面板展示网关就绪/错误状态，别只在 stderr 里自言自语。

5. **发布验收**
   - 生成 Windows 安装包。
   - 在无 Node.js 的干净 Windows VM/沙箱中安装。
   - 配置一个 mock 或真实 OpenAI-compatible 端点，验证 Delta + Done。
   - 退出后确认无孤儿进程。

6. **CI 基线**
   - 前端 build。
   - Rust test + `clippy -D warnings`。
   - sidecar 构建。
   - Tauri bundle 至少做 Windows smoke build。

### 验收标准

- 用户机器无需安装 Node.js。
- 安装目录不依赖源码路径。
- Brain sidecar 缺失时给出明确错误。
- 安装包能完成流式聊天。
- 默认测试、严格 Clippy、前端 build 全绿。

## P1：Brain 网关可靠性与协议收口

P0 完成后再做。

- 为 Prompt 增加超时和取消协议。
- Companion 请求允许被用户主动聊天抢占或丢弃。
- 网关错误改为结构化 code/status/retryable，前端按类型提示。
- 增加自动化 mock server 集成测试，减少 ignored 覆盖。
- 明确产品承诺：
  - 如果只承诺 OpenAI-compatible，就删除“原生多供应商”宣传；
  - 如果要原生 Anthropic/Google，再增加真实 provider adapter，不能只保留一个字符串字段。

## P1：记忆闭环

与网关可靠性可以并行设计，但实现排在 P0 之后。

- 修正 `facts` 表模型，增加稳定 ID、更新时间和去重策略。
- 实现事实抽取 ADD/UPDATE/DELETE。
- 实现事实查询与 Prompt 召回。
- 为摘要边界、应用重启和长期事实召回增加集成测试。
- 评估 token 计数触发，替换单纯按轮数触发。

## P2：视觉理解

当前截图只是变化检测，不是“看懂屏幕”。

- 增加截图缩放、压缩和隐私裁剪。
- 明确用户授权和出站提示。
- 建立视觉模型调用接口，避免把 base64 直接塞进普通文本协议。
- Companion 使用视觉描述，而不是只根据进程名猜测。

## P2：Live2D 实际渲染

- 接入 PIXI/Cubism 渲染层。
- 完成模型加载失败隔离。
- 将 Companion 状态映射到动作和表情。
- 处理 Cubism Core 的授权与 Bring-Your-Own-Core 流程。

## P3：语音

语音最后做，不是因为不重要，而是它依赖前面的网关取消、优先级和发布基线。

1. 音频 I/O + 设备选择
2. VAD
3. STT
4. 文字对话链路复用
5. TTS
6. barge-in 打断
7. 延迟测量和设备热插拔

## 独立小任务

以下不应插队阻塞 P0，但可以作为小 Patch 穿插：

- 全局暂停热键与托盘
- 前端组件测试
- SQLite 加密方案 Spike
- README/任务元数据持续同步

## 提交约束

每个任务保持两个提交：

1. `feat/fix/test`：代码与自动化验证
2. `docs`：任务状态、架构、运行说明与验收记录
