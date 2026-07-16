#!/usr/bin/env node
// brain-bridge-gateway：轻量多供应商 LLM 网关子进程。
//
// 职责单一：读 stdin 的 JSONL 出向消息（prompt/configure），调用
// @ai-sdk/openai-compatible 做流式对话，把结果转成 stdout 的 JSONL 入向消息。
// 不含编码 agent 工具集、不含系统提示词——这些是 Pi 的包袱，本网关不需要。
//
// 协议见 .trellis/tasks/07-16-brain-bridge-gateway/design.md 「三、协议设计」。
//
// 出向（stdin，Rust → 网关）：
//   {"type":"prompt","messages":[{"role":"system"|"user"|"assistant","text":"..."}]}
//   {"type":"configure","baseUrl":"...","model":"...","provider":"openai-compatible"}
//
// 入向（stdout，网关 → Rust）：
//   {"type":"delta","text":"..."}
//   {"type":"end"}
//   {"type":"error","message":"...","statusCode":401,"retryable":false}
//   {"type":"configured"}
//
// 密钥流转（design.md 四、）：apiKey **只从 process.env.BRAIN_API_KEY 读**，never 从
// stdin 的 JSON 消息里接收——密钥变更由 Rust 侧 respawn 本进程、以新的 env 重新拉起来
// 实现，不支持"运行时通过消息热切密钥"，这条边界见 design.md「四、3」respawn 语义。
//
// ⚠️ 关键约束（spike 实测踩过的坑，见 research/gateway-spike.md）：
// 消费 streamText() 结果**必须用 fullStream + onError**，禁止用 textStream——
// 后者在请求失败（鉴权/限流/超时等）时会静默结束、不抛错，导致故障被吞掉。

import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { streamText } from "ai";

// --- JSONL 出向消息读取：严格按字节 0x0A 分帧 -----------------------------
//
// 和 Rust 侧 JsonlFramer 同样的顾虑：Node 的 readline 会把 U+2028/U+2029 也当行
// 分隔符，如果 prompt 消息的 messages.text 里含这两个字符会被错误切断。
// 这里手写一个只按 \n 分帧的 reader，不借用 readline 模块做分帧（readline 仅在
// stderr 诊断输出时可以用，因为诊断信息本身不含用户数据）。
function createLineReader(stream, onLine) {
  let buf = Buffer.alloc(0);
  stream.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    let idx;
    while ((idx = buf.indexOf(0x0a)) !== -1) {
      let line = buf.subarray(0, idx);
      buf = buf.subarray(idx + 1);
      // 去掉尾部 \r（CRLF 兼容）。
      if (line.length > 0 && line[line.length - 1] === 0x0d) {
        line = line.subarray(0, line.length - 1);
      }
      const text = line.toString("utf8");
      if (text.length > 0) onLine(text);
    }
  });
  stream.on("end", () => {
    if (buf.length > 0) {
      const text = buf.toString("utf8");
      if (text.length > 0) onLine(text);
    }
  });
}

function writeMsg(obj) {
  // 防御性处理：Rust 端可能异常终止（崩溃/强杀），不总是走温和的 stdin.end()。
  // 这种情况下写 stdout 可能撞上 EPIPE（读端已不在了）——不加 try/catch 会变成
  // 未捕获异常，让整个 Node 进程带着难看的原生断言崩溃退出（实测复现过一次：
  // `Assertion failed: !(handle->flags & UV_HANDLE_CLOSING)`）。这里静默忽略
  // 写入失败：这个消息注定送不到了，最坏情况是这一条消息丢失，但不该让整个
  // 网关进程连崩溃方式都不体面。
  try {
    process.stdout.write(JSON.stringify(obj) + "\n");
  } catch (err) {
    logDebug("failed to write to stdout (peer likely gone):", err?.message);
  }
}

// 兜底：stdout 本身也可能异步抛 'error' 事件（EPIPE 等），不注册监听会变成
// Node 的未捕获异常导致进程崩溃。这里注册一个空处理器，只记录不崩溃。
process.stdout.on("error", (err) => {
  logDebug("stdout stream error (peer likely gone):", err?.message);
});

function logDebug(...args) {
  // 诊断信息走 stderr，不污染 stdout 协议通道；只打印非敏感内容（不含 apiKey）。
  console.error("[brain-bridge-gateway]", ...args);
}

// --- 当前配置：baseUrl/model/provider 可被 configure 消息热更新 -----------
//
// apiKey 只在进程启动时从 env 读一次，不随 configure 消息变化（密钥变化走 respawn，
// 见 design.md 四、）。
let currentConfig = {
  baseUrl: process.env.BRAIN_BASE_URL || "",
  model: process.env.BRAIN_MODEL || "",
  provider: process.env.BRAIN_PROVIDER || "openai-compatible",
};
const apiKey = process.env.BRAIN_API_KEY || undefined;

function buildProvider() {
  if (!currentConfig.baseUrl) {
    throw new Error("baseUrl 未配置，无法创建 provider");
  }
  // 目前只实现 openai-compatible 这一条路径（spike 验证过，覆盖云端反代+本地推理服务）。
  // 若未来 provider 字段出现其余值（如 "anthropic"），需要在此扩展分支——
  // 当前实现里遇到未知 provider 直接报错，不静默 fallback 到 openai-compatible，
  // 避免"以为切换了协议，实际上悄悄用错协议"这种隐蔽错误。
  if (currentConfig.provider !== "openai-compatible") {
    throw new Error(`不支持的 provider: ${currentConfig.provider}（当前只实现 openai-compatible）`);
  }
  return createOpenAICompatible({
    baseURL: currentConfig.baseUrl,
    name: "brain-bridge",
    apiKey,
  });
}

async function handlePrompt(msg) {
  const messages = (msg.messages || []).map((m) => ({
    role: m.role,
    content: m.text,
  }));

  let provider;
  try {
    provider = buildProvider();
  } catch (err) {
    writeMsg({ type: "error", message: String(err?.message || err), statusCode: null, retryable: false });
    writeMsg({ type: "end" });
    return;
  }

  const result = streamText({
    model: provider.chatModel(currentConfig.model),
    messages,
    onError: (event) => {
      // onError 和下方 fullStream 里的 error part 会重复触发同一个错误，
      // 这里只做日志记录，真正发给 Rust 的 error 消息统一在 fullStream 循环里发，
      // 避免同一个错误被发送两次。
      logDebug("onError:", event.error?.message);
    },
  });

  try {
    // ⚠️ 必须用 fullStream，不能用 textStream（见文件头注释 + research/gateway-spike.md）。
    for await (const part of result.fullStream) {
      if (part.type === "text-delta") {
        writeMsg({ type: "delta", text: part.textDelta });
      } else if (part.type === "error") {
        const err = part.error;
        writeMsg({
          type: "error",
          message: String(err?.message || err),
          statusCode: err?.statusCode ?? null,
          retryable: err?.isRetryable ?? false,
        });
      }
      // 其余 part 类型（如 tool-call 相关、finish 等）Phase 1 不需要，跳过即可，
      // 前向兼容策略同 Pi 时代：未知/不关心的类型不报错。
    }
  } catch (err) {
    // 兜底：万一 fullStream 本身抛出（理论上 spike 未观察到这种情况，但不能假设 SDK
    // 永远不变），仍然要把错误报出去，不能让整个网关进程崩溃或静默。
    writeMsg({ type: "error", message: String(err?.message || err), statusCode: null, retryable: false });
  }

  writeMsg({ type: "end" });
}

function handleConfigure(msg) {
  if (typeof msg.baseUrl === "string" && msg.baseUrl.length > 0) {
    currentConfig.baseUrl = msg.baseUrl;
  }
  if (typeof msg.model === "string" && msg.model.length > 0) {
    currentConfig.model = msg.model;
  }
  if (typeof msg.provider === "string" && msg.provider.length > 0) {
    currentConfig.provider = msg.provider;
  }
  logDebug("configured:", { baseUrl: currentConfig.baseUrl, model: currentConfig.model, provider: currentConfig.provider });
  writeMsg({ type: "configured" });
}

// --- 主循环：逐行处理出向消息，prompt 串行处理（同一时刻只处理一轮对话） -----
//
// 与 Rust 侧的 prompt_lock 序列化策略一致——网关本身不做并发多轮处理，
// 由 Rust 侧的 sidecar 保证同一时刻只发一个 prompt。这里简单起见按到达顺序
// await 处理，不做额外的队列管理。

let processing = Promise.resolve();

createLineReader(process.stdin, (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch (err) {
    logDebug("failed to parse incoming line:", line, err?.message);
    return;
  }

  if (msg.type === "prompt") {
    processing = processing.then(() => handlePrompt(msg));
  } else if (msg.type === "configure") {
    handleConfigure(msg);
  } else {
    logDebug("unknown incoming message type, skipping:", msg.type);
  }
});

process.stdin.on("end", () => {
  logDebug("stdin closed, waiting for pending prompt processing to finish before exit");
  // 不能立刻 exit：若此刻还有一个 prompt 正在流式处理（processing 链未 resolve），
  // 直接退出会把尚未发完的 delta/end 截断。等 processing 链 settle 后再退出。
  processing.finally(() => process.exit(0));
});

logDebug("gateway started", {
  baseUrl: currentConfig.baseUrl || "(未配置，等待 configure)",
  model: currentConfig.model || "(未配置，等待 configure)",
  provider: currentConfig.provider,
  hasApiKey: apiKey !== undefined,
});
