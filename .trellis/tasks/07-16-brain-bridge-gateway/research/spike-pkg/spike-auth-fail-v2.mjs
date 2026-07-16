// 反向验证 v2：加更详细的调试，看看到底 SDK 内部发生了什么。
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

async function main() {
  const provider = createOpenAICompatible({
    baseURL: "http://127.0.0.1:4001/v1",
    name: "cloud-mock",
    apiKey: "wrong-key-should-fail",
  });

  const result = streamText({
    model: provider.chatModel("cloud-mock-model"),
    messages: [{ role: "user", content: "hi" }],
  });

  let chunkCount = 0;
  let fullText = "";
  try {
    for await (const delta of result.textStream) {
      chunkCount++;
      fullText += delta;
      console.log(`  chunk#${chunkCount}:`, JSON.stringify(delta));
    }
  } catch (err) {
    console.log("OK: 迭代过程中抛错:", err?.name, err?.message);
    return;
  }
  console.log(`共收到 ${chunkCount} 个 chunk，完整文本: ${JSON.stringify(fullText)}`);

  // AI SDK v4 的 streamText 结果里通常有更多元信息，看看有没有暴露错误状态。
  const finishReason = await result.finishReason;
  const usage = await result.usage;
  console.log("finishReason:", finishReason);
  console.log("usage:", usage);

  // 关键：看 response 里有没有暴露 status
  try {
    const response = await result.response;
    console.log("response meta:", JSON.stringify(response, null, 2).slice(0, 500));
  } catch (e) {
    console.log("获取 response 失败:", e?.message);
  }
}

main().catch((err) => {
  console.log("main() 顶层捕获到错误:", err?.name, err?.message, err?.statusCode);
});
