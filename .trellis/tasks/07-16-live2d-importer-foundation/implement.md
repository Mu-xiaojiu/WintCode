# Live2D Importer Foundation 实施记录

## 阶段1：PRD + Design ✅

- 填充 PRD（model3.json 校验/扫描/占位/bring-your-own-core）
- 编写 design.md（解析结构/校验逻辑/目录扫描/前端组件/测试策略）

## 阶段2：model_manifest.rs — 解析+校验+扫描 ✅

创建 `src-tauri/src/live2d/model_manifest.rs`：
- `Model3Json` / `FileReferences` / `NamedFile` / `MotionEntry`：serde 反序列化结构
  （`#[serde(default)]` 容忍缺失字段，不设 `deny_unknown_fields` 前向兼容）
- `parse_model3(path)`：读文件 + JSON 反序列化
- `validate_model3(model3_path, model3)`：硬校验（Moc/Textures 必须存在）+ 软校验（Physics/Pose 缺失不阻塞）
- `scan_models(model_dir)`：递归目录扫描，找 `*.model3.json`，逐个 parse+validate，无效模型 log warn 跳过
- 11 个单元测试（parse/validate 边界 + scan 场景）

**校验分层**：Moc + Textures 是渲染必须（硬校验 fail）；Physics/Pose/Motions/Expressions 是增强（软校验，缺失只影响 `has_*` 标志）。

## 阶段3：mod.rs — Tauri 命令 + 类型 ✅

创建 `src-tauri/src/live2d/mod.rs`：
- `Live2DModel`：序列化类型（name/model3Path/moc3Path/textures/hasPhysics/hasPose/motionCount/expressionCount）
- `resolve_model_dir()`：`%APPDATA%/aihelper/models/`（复用 dirs-next）
- `scan_live2d_models` 命令：扫描返回 `Vec<Live2DModel>`
- `get_live2d_model_dir` 命令：返回模型目录路径

## 阶段4：接线 lib.rs ✅

- `mod live2d;`
- 注册 `scan_live2d_models` + `get_live2d_model_dir` 命令

## 阶段5：前端 ✅

修改 `src/types.ts`：
- 新增 `Live2DModel` 接口（camelCase 对齐 Rust）

创建 `src/components/Live2DStage.tsx`：
- 占位 SVG 猫娘轮廓（无模型时显示）
- 模型列表（名称 + 动作/表情/物理/姿势元数据）
- 引导提示：模型目录路径 + model3.json 放置说明 + Cubism Core 下载链接
- 启动时自动调用 `scan_live2d_models` + `get_live2d_model_dir`

修改 `src/App.tsx`：
- 在 companion-reaction 和 chat-log 之间放置 Live2DStage

修改 `src/App.css`：
- `.live2d-stage` 全套样式 + 暗色模式适配

## 阶段6：编译 + 测试 ✅

```
cargo build  → 0 errors, 6 warnings（全是既有的，无 live2d 相关）
cargo test --lib → 90 passed (新增11), 0 failed, 12 ignored
npx tsc --noEmit → 0 errors
```

## Bring-Your-Own-Core 说明

Cubism Core 运行时库（`live2dcubismcore.min.js`）有 Live2D 官方版权许可限制，不能随 App 分发。

用户需要：
1. 从 [Live2D Cubism SDK 官网](https://www.live2d.com/zh-CHS/sdk/download/cubism-sdk/) 下载 SDK
2. 从 SDK 中提取 Core 库
3. 放到指定位置（后续渲染阶段会明确具体路径和加载方式）

当前地基阶段不做实际渲染，只做模型校验+展示。渲染（PIXI.js + pixi-live2d-display + Core 加载）是后续工作。
