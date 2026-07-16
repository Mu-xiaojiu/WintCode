// spike 核心验证脚本：同一份客户端代码，只改一个 config 对象，
// 分别打"云端反代（带鉴权）"和"本地端点（无鉴权）"两个 mock 服务，
// 验证 @ai-sdk/openai-compatible + ai 的 streamText 能否在两种场景下都流式跑通，
// 且切换过程中不改一行调用代码，只改 config。
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

async function runOnce(label, config) {
  console.log(`\n=== [${label}] baseURL=${config.baseURL} model=${config.model} ===`);
  const provider = createOpenAICompatible({
    baseURL: config.baseURL,
    name: config.name,
    apiKey: config.apiKey,
  });

  const result = streamText({
    model: provider.chatModel(config.model),
    messages: [{ role: "user", content: "你好，请自我介绍一句话。" }],
  });

  let full = "";
  for await (const delta of result.textStream) {
    full += delta;
    process.stdout.write(delta);
  }
  console.log(`\n--- [${label}] 完整回复: ${full}`);
  return full;
}

async function main() {
  // 场景1：云端反代形态（带 Bearer 鉴权）。
  const cloudResult = await runOnce("cloud-mock", {
    baseURL: "http://127.0.0.1:4001/v1",
    name: "cloud-mock",
    apiKey: "cloud-fake-key-123",
    model: "cloud-mock-model",
  });

  // 场景2：本地端点形态（无鉴权）。注意：这里除了 baseURL/apiKey/model 三个配置字段，
  // 没有改任何调用代码——这正是要验证的"切换 provider 只改配置"这条核心诉求。
  const localResult = await runOnce("local-mock", {
    baseURL: "http://127.0.0.1:4002/v1",
    name: "local-mock",
    apiKey: undefined, // 本地端点无需鉴权
    model: "local-mock-model",
  });

  console.log("\n=== 验证结论 ===");
  console.log("云端场景成功:", cloudResult.length > 0);
  console.log("本地场景成功:", localResult.length > 0);
  console.log("同一份 runOnce() 调用代码，零改动，仅换 config 完成两种端点切换: true");
}

main().catch((err) => {
  console.error("spike 脚本出错:", err);
  process.exit(1);
});
