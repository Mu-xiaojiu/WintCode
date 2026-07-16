//! Live2D 模型导入器模块（对应 PRD `07-16-live2d-importer-foundation`）。
//!
//! 职责：扫描模型目录、解析 model3.json、校验文件引用、返回有效模型列表。
//! 不做实际渲染——PIXI.js + pixi-live2d-display + Cubism Core 加载是后续工作。
//!
//! 模型目录默认 `%APPDATA%/aihelper/models/`，与 brain-config.json / conversation.db 同级。

pub mod model_manifest;

use serde::Serialize;

/// 一个经过校验的 Live2D 模型（前端展示用）。
///
/// serde camelCase 对齐前端 `src/types.ts` 的 `Live2DModel`。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2DModel {
    /// 模型名称（model3.json 所在目录名）。
    pub name: String,
    /// model3.json 的绝对路径。
    pub model3_path: String,
    /// moc3 文件的绝对路径。
    pub moc3_path: String,
    /// 贴图文件相对路径列表。
    pub textures: Vec<String>,
    /// 是否有物理演算文件。
    pub has_physics: bool,
    /// 是否有姿势文件。
    pub has_pose: bool,
    /// 动作总数（所有分组合计）。
    pub motion_count: usize,
    /// 表情总数。
    pub expression_count: usize,
}

/// 解析模型目录路径：`%APPDATA%/aihelper/models/`。
///
/// 复用 `dirs-next` 的 `data_dir()`（Windows = `%APPDATA%`，macOS = `~/Library/Application Support`，
/// Linux = `~/.local/share`），与 conversation.db / brain-config.json 同根目录。
fn resolve_model_dir() -> std::path::PathBuf {
    dirs_next::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("aihelper")
        .join("models")
}

/// 扫描模型目录，返回所有有效的 Live2D 模型列表。
///
/// 模型目录不存在的视为空列表（前端会引导用户创建并放入模型）。
/// 无效模型（解析失败 / 文件缺失）会被 log warn 并跳过。
#[tauri::command]
pub fn scan_live2d_models() -> Result<Vec<Live2DModel>, String> {
    let dir = resolve_model_dir();
    Ok(model_manifest::scan_models(&dir))
}

/// 返回模型目录的绝对路径（供前端显示"把模型放到这里"）。
#[tauri::command]
pub fn get_live2d_model_dir() -> String {
    resolve_model_dir().to_string_lossy().to_string()
}
