// 反向验证：故意用错密钥打云端 mock，确认鉴权失败会被正确抛出为可辨识的错误
// （对应 architecture-reliability.md 2.1a「鉴权失败必须明确区分，不能静默」）。
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

async function main() {
  const provider = createOpenAICompatible({
    baseURL: "http://127.0.0.1:4001/v1",
    name: "cloud-mock",
    apiKey: "wrong-key-should-fail",
  });

  try {
    const result = streamText({
      model: provider.chatModel("cloud-mock-model"),
      messages: [{ role: "user", content: "hi" }],
    });
    for await (const _ of result.textStream) {
      // 期望在这里之前就抛错
    }
    console.log("FAIL: 错误密钥竟然没有报错，这是个问题");
    process.exit(1);
  } catch (err) {
    console.log("OK: 错误密钥被正确拒绝，错误信息如下：");
    console.log("  name:", err?.name);
    console.log("  message:", err?.message);
    console.log("  statusCode:", err?.statusCode);
  }
}

main();
