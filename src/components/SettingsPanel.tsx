import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { BrainProvider, BrainSettings } from "../types";

// 大脑网关设置面板（最简版，对应 07-16-brain-bridge-gateway 阶段3）。
//
// - baseUrl/model/provider：任一有值就调 save_brain_settings，Rust 侧走 configure()
//   热更新（不重启子进程）+ 落盘持久化，跨重启仍生效。
// - apiKey：只在用户真的输入了新值时才提交（不回显明文，不用空字符串表达"清空"，
//   避免"用户没填"和"用户主动清空"两种语义混淆——清空走专门的"清除密钥"按钮）。
// - 打开面板时用 get_brain_settings 回显当前 baseUrl/model/provider + 密钥"已设置/未设置"
//   状态；apiKey 输入框永远留空，不回显任何密钥相关内容。

interface Props {
  onClose: () => void;
}

const DEFAULT_PROVIDER: BrainProvider = "openai-compatible";
const SUPPORTED_PROVIDERS: Array<{ value: BrainProvider; label: string }> = [
  { value: "openai-compatible", label: "OpenAI-compatible" },
];

function isSupportedProvider(value: string): value is BrainProvider {
  return SUPPORTED_PROVIDERS.some((provider) => provider.value === value);
}

export default function SettingsPanel({ onClose }: Props) {
  const [baseUrl, setBaseUrl] = useState("");
  const [model, setModel] = useState("");
  const [provider, setProvider] = useState<BrainProvider>(DEFAULT_PROVIDER);
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [hasApiKey, setHasApiKey] = useState(false);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    invoke<BrainSettings>("get_brain_settings")
      .then((s) => {
        if (cancelled) return;
        setBaseUrl(s.baseUrl);
        setModel(s.model);
        setProvider(isSupportedProvider(s.provider) ? s.provider : DEFAULT_PROVIDER);
        setHasApiKey(s.hasApiKey);
      })
      .catch((err) => {
        if (!cancelled) setError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function handleSave() {
    setSaving(true);
    setMessage(null);
    setError(null);
    try {
      await invoke("save_brain_settings", {
        baseUrl,
        model,
        provider,
        // 只在用户真的输入了新密钥时才提交；留空则完全不带这个参数，
        // Rust 侧 `Option<String>` 收到 undefined 会是 None，不触碰已存的密钥。
        apiKey: apiKeyInput.length > 0 ? apiKeyInput : undefined,
      });
      setApiKeyInput("");
      if (apiKeyInput.length > 0) setHasApiKey(true);
      setMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleClearApiKey() {
    setSaving(true);
    setMessage(null);
    setError(null);
    try {
      await invoke("clear_brain_api_key");
      setHasApiKey(false);
      setApiKeyInput("");
      setMessage("密钥已清除");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="settings-panel">
      <div className="settings-header">
        <h2>大脑网关设置</h2>
        <button type="button" onClick={onClose}>
          关闭
        </button>
      </div>

      {loading ? (
        <p className="muted">加载中…</p>
      ) : (
        <div className="settings-form">
          <label>
            Base URL
            <input
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.currentTarget.value)}
              placeholder="https://your-gateway.example.com/v1 或 http://127.0.0.1:11434/v1"
            />
          </label>

          <label>
            Model
            <input
              value={model}
              onChange={(e) => setModel(e.currentTarget.value)}
              placeholder="模型名，如 qwen3-30b-a3b / gpt-oss-20b"
            />
          </label>

          <label>
            Provider
            <select
              value={provider}
              onChange={(e) => {
                const next = e.currentTarget.value;
                if (isSupportedProvider(next)) setProvider(next);
              }}
            >
              {SUPPORTED_PROVIDERS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>

          <label>
            API Key（{hasApiKey ? "已设置" : "未设置"}）
            <input
              type="password"
              value={apiKeyInput}
              onChange={(e) => setApiKeyInput(e.currentTarget.value)}
              placeholder="留空则不修改；本地无鉴权端点可不填"
            />
          </label>

          <div className="settings-actions">
            <button type="button" onClick={handleSave} disabled={saving}>
              保存
            </button>
            {hasApiKey && (
              <button type="button" onClick={handleClearApiKey} disabled={saving}>
                清除密钥
              </button>
            )}
          </div>

          {message && <p className="settings-message">{message}</p>}
          {error && <p className="chat-error">出错了：{error}</p>}
        </div>
      )}
    </div>
  );
}
