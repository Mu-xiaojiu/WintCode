// 补充验证：成功路径下 fullStream 的 part 类型序列 + text-delta 字段名，
// 确认 gateway.mjs 里用的 part.textDelta 字段名是真实存在的，不是猜的。
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

async function main() {
  const provider = createOpenAICompatible({
    baseURL: "http://127.0.0.1:4001/v1",
    name: "cloud-mock",
    apiKey: "cloud-fake-key-123",
  });

  const result = streamText({
    model: provider.chatModel("cloud-mock-model"),
    messages: [{ role: "user", content: "hi" }],
  });

  const typeSeq = [];
  let assembled = "";
  for await (const part of result.fullStream) {
    typeSeq.push(part.type);
    if (part.type === "text-delta") {
      assembled += part.textDelta;
    }
  }
  console.log("part type 序列:", typeSeq);
  console.log("拼接结果:", assembled);
  console.log("字段名 part.textDelta 确认存在且可用:", assembled.length > 0);
}

main().catch((e) => console.error("error:", e));
