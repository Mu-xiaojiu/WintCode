// 模拟"云端反代"端点：讲 OpenAI 协议方言，要求 Bearer 鉴权，流式 SSE 返回。
// 用于验证 spike 场景1：云端供应商（带鉴权）。
import http from "node:http";

const PORT = 4001;
const EXPECTED_KEY = "cloud-fake-key-123";

const server = http.createServer(async (req, res) => {
  if (req.method === "GET" && req.url === "/v1/models") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ data: [{ id: "cloud-mock-model" }] }));
    return;
  }

  if (req.method === "POST" && req.url === "/v1/chat/completions") {
    const auth = req.headers["authorization"];
    if (auth !== `Bearer ${EXPECTED_KEY}`) {
      res.writeHead(401, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: "unauthorized" } }));
      return;
    }

    let body = "";
    for await (const chunk of req) body += chunk;
    const parsed = JSON.parse(body || "{}");
    const stream = parsed.stream === true;

    if (!stream) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          id: "chatcmpl-mock-cloud",
          object: "chat.completion",
          model: parsed.model,
          choices: [
            { index: 0, message: { role: "assistant", content: "你好，我是云端 mock。" }, finish_reason: "stop" },
          ],
        }),
      );
      return;
    }

    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
    });
    const chunks = ["你", "好", "，", "我", "是", "云", "端", " mock", "。"];
    for (const c of chunks) {
      const payload = {
        id: "chatcmpl-mock-cloud",
        object: "chat.completion.chunk",
        model: parsed.model,
        choices: [{ index: 0, delta: { content: c }, finish_reason: null }],
      };
      res.write(`data: ${JSON.stringify(payload)}\n\n`);
      await new Promise((r) => setTimeout(r, 15));
    }
    res.write(
      `data: ${JSON.stringify({ id: "chatcmpl-mock-cloud", object: "chat.completion.chunk", model: parsed.model, choices: [{ index: 0, delta: {}, finish_reason: "stop" }] })}\n\n`,
    );
    res.write("data: [DONE]\n\n");
    res.end();
    return;
  }

  res.writeHead(404);
  res.end();
});

server.listen(PORT, () => {
  console.error(`[mock-cloud] listening on http://127.0.0.1:${PORT}/v1 (needs Bearer ${EXPECTED_KEY})`);
});
