# Live2D Importer Foundation 技术设计

## 一、模块结构

```
src-tauri/src/live2d/
  mod.rs             — 模块门面 + Tauri 命令 + Live2DModel 序列化类型
  model_manifest.rs  — model3.json 解析（serde） + 文件引用校验 + 目录扫描
```

## 二、model3.json 格式（Live2D Cubism 4）

```json
{
  "Version": 3,
  "FileReferences": {
    "Moc": "model.moc3",
    "Textures": ["textures/texture_00.png"],
    "Physics": "model.physics3.json",
    "Pose": "model.pose3.json",
    "Expressions": [{"Name": "exp1", "File": "exp1.exp3.json"}],
    "Motions": {"Idle": [{"File": "idle.motion3.json"}]}
  },
  "Groups": [...],
  "HitAreas": [...]
}
```

用 serde 反序列化，`#[serde(default)]` 容忍缺失字段（不同模型的 model3.json 字段完整度不同）。
不设 `deny_unknown_fields`——前向兼容未知字段。

## 三、校验逻辑

```
parse_model3(path) → Result<Model3Json>
  ↓ JSON 解析失败 → Err
  ↓
validate_model3(model_dir, model3) → Result<Live2DModel>
  1. FileReferences.Moc 缺失或为空 → Err
  2. Moc 文件不存在（model_dir/Moc） → Err
  3. Textures 列表为空 → Err
  4. 任一 Texture 文件不存在 → Err
  5. Physics/Pose 文件不存在 → 不 fail，仅 has_physics=false/has_pose=false
  6. 全部通过 → Ok(Live2DModel { ... })
```

**设计原则**：Moc + Textures 是渲染必须的（硬校验）；Physics/Pose/Motions/Expressions 是增强（软校验，缺失只影响体验不阻塞）。

## 四、目录扫描

```
scan_models(model_dir)
  → walkdir 递归找 *.model3.json
  → 逐个 parse + validate
  → 有效模型收集到 Vec<Live2DModel>
  → 无效模型 log warn 并跳过（不让一个坏模型阻塞整个扫描）
```

不用 `walkdir` crate——用 `std::fs::read_dir` 递归实现（模型目录结构通常很浅，2-3 层）。

## 五、Live2DModel 返回类型

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2DModel {
    pub name: String,           // 目录名或 model3.json 文件名
    pub model3_path: String,    // 绝对路径
    pub moc3_path: String,      // 绝对路径
    pub textures: Vec<String>,  // 文件名列表
    pub has_physics: bool,
    pub has_pose: bool,
    pub motion_count: usize,
    pub expression_count: usize,
}
```

## 六、前端

### types.ts

```typescript
interface Live2DModel {
  name: string;
  model3Path: string;
  moc3Path: string;
  textures: string[];
  hasPhysics: boolean;
  hasPose: boolean;
  motionCount: number;
  expressionCount: number;
}
```

### Live2DStage.tsx

- 占位区域（SVG 猫娘轮廓 + "等待 Live2D 模型"）
- 模型列表（从 scan_live2d_models 加载）
- 引导提示：模型目录路径 + Cubism Core 下载说明
- 启动时自动扫描一次

### App.tsx

- 在聊天区域侧边或上方放置 Live2DStage 组件

## 七、测试策略

### model_manifest.rs 单元测试

| 测试 | 验证点 |
|------|--------|
| parse_valid_model3 | 正常 model3.json 解析出正确字段 |
| validate_checks_moc_exists | Moc 文件不存在 → Err |
| validate_checks_textures_exist | Texture 文件不存在 → Err |
| validate_missing_physics_ok | Physics 缺失 → Ok，has_physics=false |
| scan_empty_dir | 空目录 → 空列表 |
| scan_finds_valid_model | 有有效模型 → 列表含一个 |
| scan_skips_invalid | 无效模型 → 跳过，列表不含 |
| model_name_from_directory | 模型名称从目录名推断 |

用 `tempfile` 或手动 `std::env::temp_dir()` 构造测试目录。不引入 `tempfile` crate——手动管理。
