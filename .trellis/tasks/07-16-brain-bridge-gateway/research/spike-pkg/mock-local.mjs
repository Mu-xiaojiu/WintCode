// 模拟"本地推理服务"端点（如 llama.cpp server / Ollama 的 OpenAI 兼容层）：
// 讲同一种 OpenAI 协议方言，但不要求鉴权。
// 用于验证 spike 场景2：本地端点（无鉴权）。
import http from "node:http";

const PORT = 4002;

const server = http.createServer(async (req, res) => {
  if (req.method === "GET" && req.url === "/v1/models") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ data: [{ id: "local-mock-model" }] }));
    return;
  }

  if (req.method === "POST" && req.url === "/v1/chat/completions") {
    let body = "";
    for await (const chunk of req) body += chunk;
    const parsed = JSON.parse(body || "{}");
    const stream = parsed.stream === true;

    if (!stream) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          id: "chatcmpl-mock-local",
          object: "chat.completion",
          model: parsed.model,
          choices: [
            { index: 0, message: { role: "assistant", content: "我是本地 mock 模型。" }, finish_reason: "stop" },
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
    const chunks = ["我", "是", "本", "地", " mock", "模", "型", "。"];
    for (const c of chunks) {
      const payload = {
        id: "chatcmpl-mock-local",
        object: "chat.completion.chunk",
        model: parsed.model,
        choices: [{ index: 0, delta: { content: c }, finish_reason: null }],
      };
      res.write(`data: ${JSON.stringify(payload)}\n\n`);
      await new Promise((r) => setTimeout(r, 15));
    }
    res.write(
      `data: ${JSON.stringify({ id: "chatcmpl-mock-local", object: "chat.completion.chunk", model: parsed.model, choices: [{ index: 0, delta: {}, finish_reason: "stop" }] })}\n\n`,
    );
    res.write("data: [DONE]\n\n");
    res.end();
    return;
  }

  res.writeHead(404);
  res.end();
});

server.listen(PORT, () => {
  console.error(`[mock-local] listening on http://127.0.0.1:${PORT}/v1 (no auth required)`);
});
