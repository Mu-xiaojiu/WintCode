// Pi custom-provider extension: GLM（经第三方 OpenAI 兼容代理）
//
// GLM 不是 Pi 内置 provider（已用 `pi --list-models` 验证），必须通过
// pi.registerProvider() 注册。官方和第三方都是 OpenAI 兼容端点，api 用 openai-completions。
// 加载方式: `pi --extension ./spike/pi-glm/glm-provider.ts --provider glm --model glm-5.2`
//
// 环境变量:
//   GLM_API_KEY   —— API key（必填）
//   GLM_BASE_URL  —— OpenAI 兼容端点 base，pi 在此基础上拼 /chat/completions
//                    第三方代理填它的地址（如 https://your-proxy.com/v1）；
//                    不设则 fallback 到智谱官方 https://open.bigmodel.cn/api/paas/v4
//
// 参考: pi 包自带 docs/custom-provider.md
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

export default function (pi: ExtensionAPI) {
  const baseUrl = process.env.GLM_BASE_URL || "https://open.bigmodel.cn/api/paas/v4";

  pi.registerProvider("glm", {
    name: "GLM",
    baseUrl,
    apiKey: "$GLM_API_KEY",
    api: "openai-completions",
    // OpenAI 兼容端点标准 Bearer 认证
    authHeader: true,
    models: [
      {
        id: "glm-5.2",
        name: "GLM-5.2",
        // 先关 reasoning，避开 thinking 格式兼容问题，只验证"能对话"这个最小闭环
        reasoning: false,
        input: ["text"],
        // 验证阶段不追踪成本
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
        contextWindow: 128000,
        maxTokens: 16384,
      },
      {
        id: "glm-5.1",
        name: "GLM-5.1",
        reasoning: false,
        input: ["text"],
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
        contextWindow: 128000,
        maxTokens: 16384,
      },
    ],
  });
}
