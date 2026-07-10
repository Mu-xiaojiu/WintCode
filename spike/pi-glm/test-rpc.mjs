// 最小验证脚本：起 pi --mode rpc（加载 GLM provider extension），发一条 prompt，
// 打印 GLM 流式返回的文本。验证三件事：
//   1) GLM custom provider 能注册并被 Pi 识别
//   2) RPC JSONL 协议能正常收发
//   3) GLM 真的能回复（key + 端点 + 模型名都对）
//
// 用法（git bash）:
//   GLM_API_KEY=你的key node spike/pi-glm/test-rpc.mjs "你好，用一句话介绍你自己"
// 可选: GLM_MODEL=glm-4.6 指定模型（默认 glm-4.6）
import { spawn } from "node:child_process";
import { StringDecoder } from "node:string_decoder";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const ext = path.join(here, "glm-provider.ts");
const model = process.env.GLM_MODEL || "glm-5.2";
const message = process.argv[2] || "用一句话介绍你自己，并说出你的模型名称。";

if (!process.env.GLM_API_KEY) {
  console.error("错误：未设置 GLM_API_KEY 环境变量");
  process.exit(1);
}

console.error(`[spike] provider=glm model=${model}`);
console.error(`[spike] prompt: ${message}\n[spike] reply:`);

const isWin = process.platform === "win32";
const agent = spawn(
  "npx",
  [
    "-y", "@earendil-works/pi-coding-agent",
    "--mode", "rpc", "--no-session",
    "--extension", ext,
    "--provider", "glm", "--model", model,
  ],
  // Windows 上 spawn npx(=npx.cmd) 必须带 shell:true，否则报 spawn EINVAL (Node 安全限制)
  { stdio: ["pipe", "pipe", "inherit"], shell: isWin },
);

// 严格按 \n 切 JSONL——不能用 readline，它会把 U+2028/U+2029 也当分隔符，不符合 RPC 协议。
const decoder = new StringDecoder("utf8");
let buf = "";
function handleLine(raw) {
  const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
  if (!line) return;
  let evt;
  try {
    evt = JSON.parse(line);
  } catch {
    return;
  }
  if (evt.type === "message_update" && evt.assistantMessageEvent?.type === "text_delta") {
    process.stdout.write(evt.assistantMessageEvent.delta);
  } else if (evt.type === "agent_end") {
    process.stdout.write("\n");
    agent.stdin.end();
  } else if (evt.type === "response" && evt.success === false) {
    console.error("\n[错误] 命令失败:", evt.error);
  }
}
agent.stdout.on("data", (chunk) => {
  buf += decoder.write(chunk);
  let i;
  while ((i = buf.indexOf("\n")) !== -1) {
    handleLine(buf.slice(0, i));
    buf = buf.slice(i + 1);
  }
});
agent.stdout.on("end", () => {
  buf += decoder.end();
  if (buf) handleLine(buf);
});
agent.on("close", (code) => process.exit(code ?? 0));

// 发送 prompt 命令
agent.stdin.write(JSON.stringify({ type: "prompt", message }) + "\n");
