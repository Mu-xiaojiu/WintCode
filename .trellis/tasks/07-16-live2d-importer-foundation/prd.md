# Live2D通用导入器地基（bring-your-own-core）

## 背景

AIHelper 收窄为 companion 定位（类似 neuro-sama），Live2D 形象是核心体验之一。
但 Cubism Core 运行时库有版权/分发限制——不能随 App 打包分发，用户需自行从 Live2D 官网下载。
本轮只打地基（校验/扫描/manifest/占位 UI），不做实际渲染（PIXI.js + pixi-live2d-display 是后续工作）。

## Goal

构建 Live2D 模型导入器的基础设施层：
1. Rust 端扫描模型目录、解析 `model3.json`、校验文件引用完整性。
2. 前端展示模型列表 + 占位形象区域（无模型时显示引导提示）。
3. 提供 bring-your-own-core 说明（用户去哪里下载 Cubism Core、放哪里）。

## Requirements

### 功能要求

- **模型目录**：默认 `%APPDATA%/aihelper/models/`，与 brain-config.json / conversation.db 同级。
- **model3.json 解析**：解析 Live2D Cubism 4 格式的 `*.model3.json`（FileReferences → Moc/Textures/Physics/Pose/Motions/Expressions）。
- **文件引用校验**：Moc 和 Textures 引用的文件必须存在（相对于 model3.json 所在目录），不存在则标记为无效模型。
- **目录扫描**：递归扫描模型目录，找出所有 `*.model3.json`，返回有效模型列表。
- **Tauri 命令**：
  - `scan_live2d_models()` → 返回 `Vec<Live2DModel>`
  - `get_live2d_model_dir()` → 返回模型目录路径（供前端显示"把模型放到这里"）
- **前端展示**：
  - `Live2DStage` 组件：占位形象区域 + 模型列表 + 引导提示。
  - 无模型时显示 SVG 占位角色 + "还没有 Live2D 模型" + 模型目录路径。
  - 有模型时显示模型名称列表（选中/预览是后续渲染阶段的事）。
- **bring-your-own-core 说明**：在 Live2DStage 组件中展示简短引导（Cubism Core 去哪下、怎么放）。

### Non-Goals

- **不做实际 Live2D 渲染**（PIXI.js + pixi-live2d-display + Cubism Core 加载是后续工作）。
- **不分发 Cubism Core**（版权限制，用户自己去 Live2D 官网下载）。
- **不分发示例 Live2D 模型**（版权/体积原因）。
- **不做模型导入向导**（从任意路径复制模型文件到模型目录——MVP 阶段用户手动放文件）。
- **不做模型管理 UI**（编辑/删除模型——MVP 只做扫描+展示）。

## Acceptance Criteria

- [ ] Rust `live2d` 模块创建：model3.json 解析 + 校验 + 目录扫描
- [ ] `scan_live2d_models` 命令返回有效模型列表
- [ ] `get_live2d_model_dir` 命令返回模型目录路径
- [ ] model3.json 校验：Moc/Textures 文件不存在时标记为无效
- [ ] 前端 `Live2DStage` 组件：占位 SVG + 模型列表 + 引导提示
- [ ] `cargo test --lib` 全部通过（新增测试 + 既有不回归）
- [ ] `cargo build` 零错误
- [ ] `npx tsc --noEmit` 零错误
