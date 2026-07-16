import { useState, useEffect } from "react";
import { invoke, Channel } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ChatStreamEvent, HistoryTurn, CompanionReaction } from "./types";
import PerceptionIndicator from "./components/PerceptionIndicator";
import SettingsPanel from "./components/SettingsPanel";
import Live2DStage from "./components/Live2DStage";
import VoiceIndicator from "./components/VoiceIndicator";
import "./App.css";

interface Message {
  role: "user" | "assistant";
  text: string;
}

function App() {
  const [input, setInput] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [reaction, setReaction] = useState<CompanionReaction | null>(null);

  // 启动时加载对话历史（跨重启持久化）。
  useEffect(() => {
    invoke<HistoryTurn[]>("get_conversation_history")
      .then((turns) => {
        const msgs: Message[] = turns.map((t) => ({
          role: t.role,
          text: t.text,
        }));
        setMessages(msgs);
      })
      .catch((err) => console.error("Failed to load history:", err));
  }, []);

  // 监听 companion 反应事件（companion 自动冒出的吐槽）。
  // 反应 8 秒后自动淡出，避免长期挂在界面上。
  useEffect(() => {
    let timeoutId: ReturnType<typeof setTimeout> | null = null;
    const unlisten = listen<CompanionReaction>("companion-reaction", (event) => {
      setReaction(event.payload);
      if (timeoutId) clearTimeout(timeoutId);
      timeoutId = setTimeout(() => setReaction(null), 8000);
    });
    return () => {
      if (timeoutId) clearTimeout(timeoutId);
      // listen 返回的是一个 Promise<UnlistenFn>，清理时需 then。
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, []);

  async function send() {
    const message = input.trim();
    if (!message || busy) return;

    setInput("");
    setError(null);
    // 先把用户消息和一个空的助手消息占位推进流，delta 逐字拼到占位上。
    setMessages((prev) => [
      ...prev,
      { role: "user", text: message },
      { role: "assistant", text: "" },
    ]);
    setBusy(true);

    // Tauri 2 的 ipc::Channel：点对点、无损的流式通道。
    const ch = new Channel<ChatStreamEvent>();
    ch.onmessage = (e) => {
      if (e.kind === "delta") {
        setMessages((prev) => {
          const next = [...prev];
          const last = next[next.length - 1];
          if (last && last.role === "assistant") {
            next[next.length - 1] = { role: "assistant", text: last.text + e.text };
          }
          return next;
        });
      } else if (e.kind === "done") {
        setBusy(false);
      } else if (e.kind === "error") {
        setError(e.message);
        setBusy(false);
      }
    };

    try {
      // Rust 命令参数 on_event → 前端 onEvent（Tauri 自动 snake_case ↔ camelCase）。
      await invoke("send_chat_message", { message, onEvent: ch });
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  function onSubmit(e: React.FormEvent) {
    e.preventDefault();
    void send();
  }

  return (
    <main className="container">
      <div className="app-header-row">
        <h1>AIHelper</h1>
        <button type="button" onClick={() => setShowSettings(true)}>
          ⚙ 设置
        </button>
      </div>
      <p className="muted">通用大脑网关已就绪。输入一句话试试。</p>

      {showSettings && (
        <SettingsPanel onClose={() => setShowSettings(false)} />
      )}

      <PerceptionIndicator />

      {reaction && (
        <div className="companion-reaction">
          <span className="companion-reaction-icon">💬</span>
          <span className="companion-reaction-text">{reaction.text}</span>
        </div>
      )}

      <Live2DStage />

      <VoiceIndicator />

      <div className="chat-log">
        {messages.map((m, i) => (
          <div key={i} className={`chat-msg chat-msg-${m.role}`}>
            <span className="chat-role">{m.role === "user" ? "你" : "助手"}</span>
            <span className="chat-text">{m.text}</span>
          </div>
        ))}
        {busy && <div className="chat-busy">助手正在回复…</div>}
      </div>

      {error && <div className="chat-error">出错了：{error}</div>}

      <form className="row" onSubmit={onSubmit}>
        <input
          id="chat-input"
          value={input}
          onChange={(e) => setInput(e.currentTarget.value)}
          placeholder="说点什么…"
          disabled={busy}
        />
        <button type="submit" disabled={busy || input.trim().length === 0}>
          发送
        </button>
      </form>
    </main>
  );
}

export default App;
