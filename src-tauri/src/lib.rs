//! AIHelper Tauri 应用入口（对应 design 五）。

mod commands;
mod error;
mod event_bus;
mod pi_bridge;

use crate::commands::AppState;
use crate::event_bus::EventBus;
use crate::pi_bridge::{PiBridge, SidecarConfig};
use std::path::PathBuf;

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

/// 解析 Pi sidecar 启动配置。
///
/// - `extension_path`：默认 `pi-extensions/glm-provider.ts`（相对当前工作目录，dev 期 cwd 为
///   `src-tauri/`）；可被 `AIHELPER_PI_EXTENSION`（绝对路径）覆盖。
///   TODO: 后续做正式配置面板时，把路径/provider/model 移到设置项（见 roadmap 阶段4）。
/// - `provider`：本期固定 `glm`。
/// - `model`：默认 `glm-5.2`，可被 `GLM_MODEL` 覆盖。
///
/// **注意**：`GLM_API_KEY` **不**在这里读取——它由父进程环境自动继承给 pi 子进程，
/// Rust 端从不接触 key 的值（见 `pi_bridge::sidecar` 的凭据安全说明）。
fn resolve_sidecar_config() -> SidecarConfig {
    let extension_path = match std::env::var_os("AIHELPER_PI_EXTENSION") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from("pi-extensions/glm-provider.ts"),
    };
    let model = std::env::var("GLM_MODEL").unwrap_or_else(|_| "glm-5.2".to_string());
    SidecarConfig {
        extension_path,
        provider: "glm".to_string(),
        model,
        enable_tools: false, // Phase 1 仅对话；当前网关不支持带 tools 的请求
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,aihelper_lib=debug")),
        )
        .init();

    let bus = EventBus::new();
    let pi_bridge = PiBridge::new(resolve_sidecar_config());
    let pi_bridge_for_exit = pi_bridge.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState { bus, pi_bridge })
        .invoke_handler(tauri::generate_handler![greet, commands::send_chat_message])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |_app, event| {
            // app 退出时主动 kill pi 子进程，不留孤儿（reliability 2.1）。
            // 用同步 kill，无需 async runtime。
            if let tauri::RunEvent::Exit = event {
                pi_bridge_for_exit.shutdown_sync();
            }
        });
}
