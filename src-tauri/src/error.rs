//! 统一错误类型。
//!
//! 命令边界（`#[tauri::command]`）把 `AppError` 转成 `String` 返回给前端；
//! 前端展示友好文案。**任何错误信息都不得包含 `GLM_API_KEY` 等凭据**——
//! 凭据只从环境变量读取并传给 pi 子进程环境，不进错误链、不进日志。

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("pi sidecar spawn failed: {0}")]
    Spawn(String),

    #[error("pi process exited unexpectedly (code={code:?})")]
    ProcessExited { code: Option<i32> },

    #[error("jsonl parse error: {0}")]
    Jsonl(#[from] serde_json::Error),

    #[error("pi rpc error: {0}")]
    Rpc(String),

    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("credential store error: {0}")]
    Credential(#[from] crate::brain_bridge::CredentialError),
}

impl From<AppError> for String {
    /// Tauri 命令返回 `Result<_, String>` 的便捷转换。
    fn from(e: AppError) -> Self {
        e.to_string()
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
