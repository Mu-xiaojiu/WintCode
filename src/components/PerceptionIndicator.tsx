import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { PerceptionUpdate, Scene, ScreenCaptured } from "../types";

// 场景 → 中文文案（Coding→"写代码"、Browsing→"浏览"…）。Unknown 不显文案。
const SCENE_LABEL: Partial<Record<Scene, string>> = {
  coding: "写代码",
  browsing: "浏览",
  reading: "阅读",
  terminal: "终端",
  file_explorer: "文件管理器",
  communication: "通讯",
};

/**
 * 感知状态指示器（阶段2a）。
 *
 * - 监听 Tauri 事件 `perception-update`，显示当前活动窗口的场景 + 进程名；
 * - 命中敏感黑名单（blocked）时隐藏进程名，显示"敏感窗口已隐藏"；
 * - 暂停按钮：乐观翻转本地状态 + invoke `set_perception_paused`；暂停后前端显示"已暂停"，
 *   perception 侧停止检测，恢复后事件继续推送。
 */
export default function PerceptionIndicator() {
  const [processName, setProcessName] = useState<string>("");
  const [scene, setScene] = useState<Scene>("unknown");
  const [paused, setPaused] = useState<boolean>(false);
  const [blocked, setBlocked] = useState<boolean>(false);
  const [capturedAt, setCapturedAt] = useState<number | null>(null);

  useEffect(() => {
    // Rust 后端在 Windows 之外不产事件；非 Windows 下这个 listener 静默收不到，无副作用。
    const unlisten = listen<PerceptionUpdate>("perception-update", (e) => {
      const p = e.payload;
      setProcessName(p.processName);
      setScene(p.scene);
      setBlocked(p.blocked);
      // 注意：paused 不从这里取——它是按钮本地状态（见 togglePaused）。
      // 若随感知事件回灌会与按钮乐观翻转竞态。
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    // 阶段2b：screen-captured 事件（无 image，只证明"已捕获"这个事实）。
    const unlisten = listen<ScreenCaptured>("screen-captured", (e) => {
      setCapturedAt(e.payload.capturedAt);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  async function togglePaused() {
    const next = !paused;
    // 乐观翻转；命令只是翻转 AtomicBool，几乎不会失败。
    setPaused(next);
    try {
      await invoke("set_perception_paused", { paused: next });
    } catch (err) {
      // 失败则回退。
      setPaused(!next);
      console.error("set_perception_paused failed", err);
    }
  }

  const sceneLabel = SCENE_LABEL[scene];
  const capturedLabel = capturedAt
    ? `已捕获 @${new Date(capturedAt * 1000).toLocaleTimeString()}`
    : null;

  return (
    <div className="perception-bar">
      <span className="perception-dot" data-paused={paused} data-blocked={blocked} />
      {paused ? (
        <span className="perception-state">已暂停感知</span>
      ) : blocked ? (
        <span className="perception-state">敏感窗口已隐藏</span>
      ) : (
        <span className="perception-state">
          {sceneLabel ? `正在${sceneLabel}` : "感知中"}
          {processName ? ` · ${processName}` : ""}
        </span>
      )}
      {!paused && !blocked && capturedLabel && (
        <span className="perception-captured">{capturedLabel}</span>
      )}
      <button
        type="button"
        className="perception-toggle"
        onClick={() => void togglePaused()}
        aria-pressed={paused}
      >
        {paused ? "恢复" : "暂停"}
      </button>
    </div>
  );
}
