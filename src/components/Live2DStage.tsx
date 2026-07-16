import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Live2DModel } from "../types";

/// Live2D 形象舞台组件。
///
/// 当前是地基阶段——不做实际渲染（PIXI.js + pixi-live2d-display + Cubism Core 是后续工作）。
/// 展示：
/// - 占位 SVG 形象（无模型时）
/// - 可用模型列表（从 scan_live2d_models 加载）
/// - 引导提示（模型目录路径 + Cubism Core 下载说明）
function Live2DStage() {
  const [models, setModels] = useState<Live2DModel[]>([]);
  const [modelDir, setModelDir] = useState("");
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    // 加载模型目录路径 + 扫描模型。
    Promise.all([
      invoke<string>("get_live2d_model_dir"),
      invoke<Live2DModel[]>("scan_live2d_models"),
    ])
      .then(([dir, list]) => {
        setModelDir(dir);
        setModels(list);
      })
      .catch((err) => console.error("Failed to scan Live2D models:", err))
      .finally(() => setLoading(false));
  }, []);

  return (
    <div className="live2d-stage">
      {/* 占位形象区域——有模型后这里会变成 PIXI canvas */}
      <div className="live2d-canvas-placeholder">
        <svg
          className="live2d-placeholder-avatar"
          viewBox="0 0 120 120"
          width="80"
          height="80"
        >
          {/* 简易猫娘轮廓占位 */}
          <circle cx="60" cy="55" r="35" fill="#f0d0b0" stroke="#d0a080" strokeWidth="1.5" />
          {/* 猫耳 */}
          <polygon points="30,30 42,50 22,48" fill="#f0d0b0" stroke="#d0a080" strokeWidth="1.5" />
          <polygon points="90,30 98,48 78,50" fill="#f0d0b0" stroke="#d0a080" strokeWidth="1.5" />
          <polygon points="33,33 40,47 27,46" fill="#ffd0c0" />
          <polygon points="87,33 93,47 82,47" fill="#ffd0c0" />
          {/* 眼睛 */}
          <ellipse cx="46" cy="55" rx="4" ry="6" fill="#5a3a2a" />
          <ellipse cx="74" cy="55" rx="4" ry="6" fill="#5a3a2a" />
          {/* 嘴 */}
          <path d="M 55 68 Q 60 72 65 68" stroke="#d08070" strokeWidth="1.5" fill="none" />
        </svg>
        <p className="live2d-placeholder-text">
          {models.length > 0 ? "模型已就绪（渲染功能开发中）" : "等待 Live2D 模型…"}
        </p>
      </div>

      {/* 模型列表 */}
      {models.length > 0 && (
        <div className="live2d-model-list">
          <h3>可用模型（{models.length}）</h3>
          {models.map((m) => (
            <div key={m.model3Path} className="live2d-model-item">
              <span className="live2d-model-name">{m.name}</span>
              <span className="live2d-model-meta">
                {m.motionCount} 动作 · {m.expressionCount} 表情
                {m.hasPhysics && " · 物理"}
                {m.hasPose && " · 姿势"}
              </span>
            </div>
          ))}
        </div>
      )}

      {/* 引导提示 */}
      {modelDir && (
        <div className="live2d-guide">
          <p className="live2d-guide-dir">
            模型目录：<code>{modelDir}</code>
          </p>
          <p className="live2d-guide-hint">
            把 <code>*.model3.json</code> 所在的文件夹放到上面的目录里。
          </p>
          <p className="live2d-guide-core">
            Cubism Core 运行时需自行下载（<a
              href="https://www.live2d.com/zh-CHS/sdk/download/cubism-sdk/"
              target="_blank"
              rel="noopener noreferrer"
            >官网</a>），版权原因不随 App 分发。
          </p>
        </div>
      )}

      {loading && <p className="live2d-loading">扫描中…</p>}
    </div>
  );
}

export default Live2DStage;
