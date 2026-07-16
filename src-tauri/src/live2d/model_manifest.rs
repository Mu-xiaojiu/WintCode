//! Live2D model3.json 解析 + 文件引用校验 + 目录扫描。
//!
//! Live2D Cubism 4 模型清单格式（`*.model3.json`）定义了模型的文件引用结构：
//! Moc（模型网格）、Textures（贴图）、Physics（物理演算）、Pose（姿势）、
//! Motions（动作）、Expressions（表情）。
//!
//! 校验分两层：
//! - **硬校验**：Moc + Textures 必须存在（渲染必须）。
//! - **软校验**：Physics/Pose/Motions/Expressions 缺失不阻塞，仅影响 `has_*` 标志。

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

// ───────────────────────── model3.json 反序列化结构 ─────────────────────────

/// `model3.json` 顶层结构。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Model3Json {
    #[serde(rename = "Version", default)]
    #[allow(dead_code)]
    pub version: u32,
    #[serde(rename = "FileReferences", default)]
    pub file_references: FileReferences,
}

/// `FileReferences` 段——模型引用的所有外部文件。
#[derive(Debug, Clone, Deserialize, Default)]
pub(crate) struct FileReferences {
    /// 模型网格文件（`.moc3`）。**必须存在**。
    #[serde(rename = "Moc", default)]
    pub moc: Option<String>,
    /// 贴图文件列表。**全部必须存在**。
    #[serde(rename = "Textures", default)]
    pub textures: Vec<String>,
    /// 物理演算文件。缺失不阻塞。
    #[serde(rename = "Physics", default)]
    pub physics: Option<String>,
    /// 姿势文件。缺失不阻塞。
    #[serde(rename = "Pose", default)]
    pub pose: Option<String>,
    /// 表情列表。
    #[serde(rename = "Expressions", default)]
    pub expressions: Vec<NamedFile>,
    /// 动作字典（按组分类，如 "Idle"、"TapBody"）。
    #[serde(rename = "Motions", default)]
    pub motions: HashMap<String, Vec<MotionEntry>>,
}

/// 带名称的文件引用（Expressions 列表元素）。
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct NamedFile {
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "File", default)]
    pub file: String,
}

/// 动作条目（Motions 列表元素）。
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct MotionEntry {
    #[serde(rename = "File", default)]
    pub file: String,
}

// ───────────────────────── 校验 + 扫描 ─────────────────────────

/// 解析 model3.json 文件。
///
/// `path` 指向 `*.model3.json` 文件。返回解析后的 `Model3Json` 或错误。
pub(crate) fn parse_model3(path: &Path) -> Result<Model3Json, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 model3.json 失败: {e}"))?;
    serde_json::from_str::<Model3Json>(&content)
        .map_err(|e| format!("解析 model3.json 失败: {e}"))
}

/// 校验 model3.json 的文件引用完整性，生成 `Live2DModel` 元数据。
///
/// `model3_path` 是 model3.json 的绝对路径，`model_dir` 是它所在的目录
/// （文件引用相对于此目录解析）。
pub(crate) fn validate_model3(
    model3_path: &Path,
    model3: &Model3Json,
) -> Result<super::Live2DModel, String> {
    let model_dir = model3_path
        .parent()
        .ok_or_else(|| "model3.json 没有父目录".to_string())?;

    let fr = &model3.file_references;

    // 硬校验：Moc 必须有且存在。
    let moc_rel = fr.moc.as_deref().filter(|s| !s.is_empty())
        .ok_or_else(|| "FileReferences.Moc 缺失".to_string())?;
    let moc_path = model_dir.join(moc_rel);
    if !moc_path.exists() {
        return Err(format!("Moc 文件不存在: {}", moc_path.display()));
    }

    // 硬校验：Textures 不能为空，且全部存在。
    if fr.textures.is_empty() {
        return Err("FileReferences.Textures 为空".to_string());
    }
    for tex in &fr.textures {
        let tex_path = model_dir.join(tex);
        if !tex_path.exists() {
            return Err(format!("Texture 文件不存在: {}", tex_path.display()));
        }
    }

    // 软校验：Physics / Pose 缺失不阻塞。
    let has_physics = fr
        .physics
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|p| model_dir.join(p).exists())
        .unwrap_or(false);
    let has_pose = fr
        .pose
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|p| model_dir.join(p).exists())
        .unwrap_or(false);

    // 统计动作和表情数量。
    let motion_count: usize = fr.motions.values().map(|v| v.len()).sum();
    let expression_count = fr.expressions.len();

    // 模型名称：优先用 model3.json 所在目录名，兜底用文件名。
    let name = model_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            model3_path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string()
        });

    Ok(super::Live2DModel {
        name,
        model3_path: model3_path.to_string_lossy().to_string(),
        moc3_path: moc_path.to_string_lossy().to_string(),
        textures: fr.textures.clone(),
        has_physics,
        has_pose,
        motion_count,
        expression_count,
    })
}

/// 递归扫描目录，找出所有 `*.model3.json`，解析 + 校验，返回有效模型列表。
///
/// 无效模型（解析失败 / 文件缺失）会被 log warn 并跳过，不影响其他模型的扫描。
pub fn scan_models(model_dir: &Path) -> Vec<super::Live2DModel> {
    let mut results = Vec::new();
    if !model_dir.exists() {
        return results;
    }
    let mut stack = vec![model_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if is_model3_json(&path) {
                match parse_model3(&path) {
                    Ok(model3) => match validate_model3(&path, &model3) {
                        Ok(model) => results.push(model),
                        Err(e) => {
                            tracing::warn!(
                                path = %path.display(),
                                error = %e,
                                "live2d: 模型校验失败，跳过"
                            );
                        }
                    },
                    Err(e) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %e,
                            "live2d: model3.json 解析失败，跳过"
                        );
                    }
                }
            }
        }
    }
    results
}

/// 判断路径是否为 model3.json 文件（后缀匹配，大小写不敏感）。
fn is_model3_json(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            // 匹配 `.model3.json`——实际文件名是 `xxx.model3.json`，
            // std::path::extension 只取最后一个 `.` 后面的部分（`json`），
            // 所以需要检查文件名是否以 `.model3.json` 结尾。
            lower == "json" && path.to_string_lossy().to_lowercase().ends_with(".model3.json")
        })
        .unwrap_or(false)
}

// ───────────────────────── 单元测试 ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 创建临时测试目录，返回路径。测试结束后由调用方清理。
    fn temp_test_dir(test_name: &str) -> PathBuf {
        let base = std::env::temp_dir().join("aihelper-live2d-tests").join(test_name);
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("创建测试目录失败");
        base
    }

    /// 在指定目录下创建一个假模型（model3.json + moc3 + texture）。
    fn make_fake_model(dir: &Path, name: &str) {
        let model_dir = dir.join(name);
        fs::create_dir_all(&model_dir).unwrap();
        // moc3 文件（内容不重要，只检查存在性）。
        fs::write(model_dir.join(format!("{name}.moc3")), b"fake moc3").unwrap();
        // 贴图。
        let tex_dir = model_dir.join("textures");
        fs::create_dir_all(&tex_dir).unwrap();
        fs::write(tex_dir.join("texture_00.png"), b"fake png").unwrap();
        // model3.json。
        let json = format!(
            r#"{{
                "Version": 3,
                "FileReferences": {{
                    "Moc": "{name}.moc3",
                    "Textures": ["textures/texture_00.png"],
                    "Physics": "{name}.physics3.json",
                    "Pose": null,
                    "Motions": {{
                        "Idle": [{{"File": "idle.motion3.json"}}]
                    }}
                }}
            }}"#
        );
        fs::write(model_dir.join(format!("{name}.model3.json")), json).unwrap();
        // physics 文件。
        fs::write(model_dir.join(format!("{name}.physics3.json")), b"{}").unwrap();
    }

    #[test]
    fn parse_valid_model3() {
        let dir = temp_test_dir("parse_valid");
        make_fake_model(&dir, "TestModel");
        let path = dir.join("TestModel").join("TestModel.model3.json");
        let model3 = parse_model3(&path).expect("解析应该成功");
        assert_eq!(model3.version, 3);
        assert_eq!(model3.file_references.moc.as_deref(), Some("TestModel.moc3"));
        assert_eq!(model3.file_references.textures, vec!["textures/texture_00.png"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_passes_for_complete_model() {
        let dir = temp_test_dir("validate_ok");
        make_fake_model(&dir, "Complete");
        let path = dir.join("Complete").join("Complete.model3.json");
        let model3 = parse_model3(&path).unwrap();
        let model = validate_model3(&path, &model3).expect("校验应该通过");
        assert_eq!(model.name, "Complete");
        assert!(model.has_physics);
        assert!(!model.has_pose); // Pose: null
        assert_eq!(model.motion_count, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_fails_when_moc_missing() {
        let dir = temp_test_dir("moc_missing");
        make_fake_model(&dir, "NoMoc");
        // 删掉 moc3 文件。
        fs::remove_file(dir.join("NoMoc").join("NoMoc.moc3")).unwrap();
        let path = dir.join("NoMoc").join("NoMoc.model3.json");
        let model3 = parse_model3(&path).unwrap();
        let result = validate_model3(&path, &model3);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Moc 文件不存在"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_fails_when_texture_missing() {
        let dir = temp_test_dir("tex_missing");
        make_fake_model(&dir, "NoTex");
        // 删掉贴图文件。
        fs::remove_file(
            dir.join("NoTex")
                .join("textures")
                .join("texture_00.png"),
        )
        .unwrap();
        let path = dir.join("NoTex").join("NoTex.model3.json");
        let model3 = parse_model3(&path).unwrap();
        let result = validate_model3(&path, &model3);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Texture 文件不存在"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_ok_when_physics_missing() {
        let dir = temp_test_dir("no_physics");
        let model_dir = dir.join("Simple");
        fs::create_dir_all(&model_dir).unwrap();
        fs::write(model_dir.join("Simple.moc3"), b"fake").unwrap();
        fs::write(model_dir.join("tex.png"), b"fake").unwrap();
        let json = r#"{
            "Version": 3,
            "FileReferences": {
                "Moc": "Simple.moc3",
                "Textures": ["tex.png"]
            }
        }"#;
        fs::write(model_dir.join("Simple.model3.json"), json).unwrap();
        let path = model_dir.join("Simple.model3.json");
        let model3 = parse_model3(&path).unwrap();
        let model = validate_model3(&path, &model3).expect("校验应该通过");
        assert!(!model.has_physics);
        assert_eq!(model.expression_count, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_empty_dir() {
        let dir = temp_test_dir("empty");
        let models = scan_models(&dir);
        assert!(models.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_finds_valid_model() {
        let dir = temp_test_dir("scan_valid");
        make_fake_model(&dir, "Alpha");
        let models = scan_models(&dir);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "Alpha");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_finds_multiple_models() {
        let dir = temp_test_dir("scan_multi");
        make_fake_model(&dir, "Alpha");
        make_fake_model(&dir, "Beta");
        let models = scan_models(&dir);
        assert_eq!(models.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_skips_invalid_model() {
        let dir = temp_test_dir("scan_invalid");
        make_fake_model(&dir, "Good");
        // 创建一个坏模型（缺 moc3）。
        let bad_dir = dir.join("Bad");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(
            bad_dir.join("Bad.model3.json"),
            r#"{"Version":3,"FileReferences":{"Moc":"missing.moc3","Textures":["t.png"]}}"#,
        )
        .unwrap();
        let models = scan_models(&dir);
        assert_eq!(models.len(), 1, "只有 Good 应该通过，Bad 应被跳过");
        assert_eq!(models[0].name, "Good");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_nonexistent_dir_returns_empty() {
        let models = scan_models(Path::new("/nonexistent/path/that/does/not/exist"));
        assert!(models.is_empty());
    }

    #[test]
    fn model_name_from_directory() {
        let dir = temp_test_dir("name_test");
        let custom_dir = dir.join("MyCustomName");
        fs::create_dir_all(&custom_dir).unwrap();
        fs::write(custom_dir.join("model.moc3"), b"").unwrap();
        fs::write(custom_dir.join("tex.png"), b"").unwrap();
        fs::write(
            custom_dir.join("MyCustomName.model3.json"),
            r#"{"Version":3,"FileReferences":{"Moc":"model.moc3","Textures":["tex.png"]}}"#,
        )
        .unwrap();
        let models = scan_models(&dir);
        assert_eq!(models[0].name, "MyCustomName");
        let _ = fs::remove_dir_all(&dir);
    }
}
