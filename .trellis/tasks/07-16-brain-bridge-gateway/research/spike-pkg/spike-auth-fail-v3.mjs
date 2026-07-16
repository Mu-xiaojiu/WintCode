// 反向验证 v3：改用 onError 回调 + fullStream（而非会静默吞错的 textStream），
// 验证鉴权失败能否被正确捕获成可辨识的错误。
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

async function main() {
  const provider = createOpenAICompatible({
    baseURL: "http://127.0.0.1:4001/v1",
    name: "cloud-mock",
    apiKey: "wrong-key-should-fail",
  });

  let caughtViaOnError = null;

  const result = streamText({
    model: provider.chatModel("cloud-mock-model"),
    messages: [{ role: "user", content: "hi" }],
    onError: (event) => {
      caughtViaOnError = event.error;
    },
  });

  const parts = [];
  for await (const part of result.fullStream) {
    parts.push(part.type);
    if (part.type === "error") {
      console.log("OK: fullStream 收到 error part:");
      console.log("  errorType:", part.error?.constructor?.name);
      console.log("  message:", part.error?.message);
      console.log("  statusCode:", part.error?.statusCode);
      console.log("  isRetryable:", part.error?.isRetryable);
    }
  }
  console.log("fullStream 收到的 part 类型序列:", parts);
  console.log("onError 回调是否触发:", caughtViaOnError !== null);
  if (caughtViaOnError) {
    console.log("  onError.error.message:", caughtViaOnError?.message);
    console.log("  onError.error.statusCode:", caughtViaOnError?.statusCode);
  }
}

main().catch((err) => {
  console.log("main() 顶层捕获:", err?.name, err?.message);
});
