//! AIHelper Tauri 应用入口（对应 design 五）。

mod commands;
mod error;
mod event_bus;
mod perception;
mod pi_bridge;

use crate::commands::AppState;
use crate::event_bus::EventBus;
use crate::perception::foreground_hook::{self, ForegroundHookHandle};
use crate::pi_bridge::{PiBridge, SidecarConfig};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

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
    let paused = Arc::new(AtomicBool::new(false));

    // hook handle 生命周期：setup 里起 hook（拿 receiver），Exit 回调里 shutdown。
    // 用 Arc<Mutex<Option<...>>> 在两处共享——setup 写入、Exit take 出来 shutdown。
    // （ForegroundHookHandle::shutdown 是 &mut self 且 take 内部 stop/join，无法 clone，
    //   所以用 slot：Exit 时 take → shutdown，干净退出不留孤儿线程。）
    let hook_handle_slot: Arc<Mutex<Option<ForegroundHookHandle>>> = Arc::new(Mutex::new(None));

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            bus: bus.clone(),
            pi_bridge,
            paused: paused.clone(),
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            commands::send_chat_message,
            commands::set_perception_paused
        ])
        .setup({
            let bus = bus.clone();
            let paused = paused.clone();
            let hook_slot = hook_handle_slot.clone();
            move |app| {
                // 起前台窗口 hook（专用 OS 线程 + SetWinEventHook），拿 receiver。
                let (hook_rx, hook_handle) = foreground_hook::start();
                *hook_slot.lock().expect("hook slot poisoned") = Some(hook_handle);

                // 感知任务：消费 hook 的 hwnd 流 → 去抖 → 隐私过滤 → publish WindowFocused。
                // 播种当前前台（hook 不报启动时已存在的前台窗口）；非 Windows 返回 None（不播种）。
                // 用 tauri 的 async runtime 起（setup 不一定在 tokio current-thread 上下文里）。
                let seed = perception::get_active_window();
                tauri::async_runtime::spawn(perception::run_perception(
                    bus.clone(),
                    hook_rx,
                    paused.clone(),
                    None,
                    seed,
                    None, // capture_fetcher：默认 None，用 xcap capture_window（阶段2b）
                ));

                // 感知 bridge：订阅 bus → emit perception-update 给前端（UI 安全载荷）。
                tauri::async_runtime::spawn(commands::run_perception_bridge(
                    app.handle().clone(),
                    bus.clone(),
                ));

                // 屏幕捕获 bridge（阶段2b）：订阅 bus → emit screen-captured 给前端（无 image）。
                tauri::async_runtime::spawn(commands::run_screen_captured_bridge(
                    app.handle().clone(),
                    bus.clone(),
                ));

                Ok(())
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run({
            let hook_slot = hook_handle_slot.clone();
            move |_app, event| {
                if let tauri::RunEvent::Exit = event {
                    // hook shutdown：置位标志 → hook 线程 PeekMessage 循环退出 → UnhookWinEvent
                    // → join；receiver 随之关闭，perception 任务 loop 自然结束。
                    if let Some(mut h) = hook_slot.lock().expect("hook slot poisoned").take() {
                        h.shutdown();
                    }
                    // pi 子进程同步 kill（reliability 2.1，不留孤儿）。
                    pi_bridge_for_exit.shutdown_sync();
                }
            }
        });
}
