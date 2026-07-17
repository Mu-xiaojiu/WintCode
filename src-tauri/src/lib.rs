//! AIHelper Tauri 应用入口（对应 design 五）。

mod brain_bridge;
mod commands;
mod companion_reactor;
mod error;
mod event_bus;
mod live2d;
mod memory;
mod perception;
mod voice;

use crate::brain_bridge::{BrainBridge, BrainConfig};
use crate::commands::AppState;
use crate::event_bus::EventBus;
use crate::memory::session::{ConversationSession, SessionConfig};
use crate::memory::store::MemoryStore;
use crate::perception::foreground_hook::{self, ForegroundHookHandle};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

/// 解析大脑网关脚本的绝对/相对路径。
///
/// 默认 `src/brain_bridge/gateway/gateway.mjs`（相对当前工作目录，dev 期 cwd 为
/// `src-tauri/`）；可被 `AIHELPER_BRAIN_GATEWAY`（绝对路径）覆盖，供打包后的正式路径使用。
fn resolve_gateway_script_path() -> PathBuf {
    match std::env::var_os("AIHELPER_BRAIN_GATEWAY") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from("src/brain_bridge/gateway/gateway.mjs"),
    }
}

/// 解析大脑网关的初始配置（baseUrl/model/provider，**不含 apiKey**——密钥走
/// `brain_bridge::credentials` 的系统安全存储，与这里的非敏感配置物理分开）。
///
/// 优先级：已保存的本地配置文件（`brain_bridge::config::load`，用户上次在设置面板保存过）
/// > 环境变量（`BRAIN_BASE_URL`/`BRAIN_MODEL`/`BRAIN_PROVIDER`，供开发/测试场景快速指定）
/// > 空默认值（`provider` 默认 `"openai-compatible"`，其余留空——留空时 `spawn_gateway`
/// 会在 gateway.mjs 侧因缺 baseUrl 而返回明确的 `error` 消息，不会静默失败，
/// 见 `gateway.mjs` 的 `buildProvider` 校验）。
fn resolve_brain_config() -> BrainConfig {
    if let Some(persisted) = brain_bridge::config::load() {
        return persisted;
    }
    BrainConfig {
        base_url: std::env::var("BRAIN_BASE_URL").unwrap_or_default(),
        model: std::env::var("BRAIN_MODEL").unwrap_or_default(),
        provider: std::env::var("BRAIN_PROVIDER")
            .unwrap_or_else(|_| "openai-compatible".to_string()),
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
    let brain_bridge = BrainBridge::new(resolve_gateway_script_path(), resolve_brain_config());
    let brain_bridge_for_exit = brain_bridge.clone();
    let paused = Arc::new(AtomicBool::new(false));

    // 记忆子系统：初始化 SQLite + ConversationSession。
    // DB 路径：%APPDATA%/aihelper/conversation.db（与 brain-config.json 同目录）。
    let session = tauri::async_runtime::block_on(async {
        let db_dir = dirs_next::data_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("aihelper");
        let _ = std::fs::create_dir_all(&db_dir);
        let db_path = db_dir.join("conversation.db");
        let store = Arc::new(
            MemoryStore::open(&db_path)
                .await
                .expect("failed to open conversation database"),
        );
        Arc::new(tokio::sync::Mutex::new(
            ConversationSession::load(store, "default", SessionConfig::default())
                .await
                .expect("failed to load conversation session"),
        ))
    });

    // hook handle 生命周期：setup 里起 hook（拿 receiver），Exit 回调里 shutdown。
    // 用 Arc<Mutex<Option<...>>> 在两处共享——setup 写入、Exit take 出来 shutdown。
    // （ForegroundHookHandle::shutdown 是 &mut self 且 take 内部 stop/join，无法 clone，
    //   所以用 slot：Exit 时 take → shutdown，干净退出不留孤儿线程。）
    let hook_handle_slot: Arc<Mutex<Option<ForegroundHookHandle>>> = Arc::new(Mutex::new(None));

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            bus: bus.clone(),
            brain_bridge: brain_bridge.clone(),
            paused: paused.clone(),
            session: session.clone(),
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            commands::send_chat_message,
            commands::set_perception_paused,
            commands::get_brain_settings,
            commands::save_brain_settings,
            commands::clear_brain_api_key,
            commands::get_conversation_history,
            live2d::scan_live2d_models,
            live2d::get_live2d_model_dir,
            voice::get_voice_status,
            voice::get_voice_config
        ])
        .setup({
            let bus = bus.clone();
            let paused = paused.clone();
            let hook_slot = hook_handle_slot.clone();
            let brain_bridge_for_reactor = brain_bridge.clone();
            let session_for_reactor = session.clone();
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

                // Companion 反应器：订阅 bus → 冷却/概率闸门 → brain_bridge 生成吐槽 →
                // emit companion-reaction 给前端。与 perception bridge / screen-captured bridge
                // 各自独立订阅，互不干扰。brain_bridge 的 prompt_lock 保证与聊天请求串行化。
                tauri::async_runtime::spawn(companion_reactor::run_companion_reactor(
                    app.handle().clone(),
                    bus.clone(),
                    brain_bridge_for_reactor.clone(),
                    session_for_reactor.clone(),
                    companion_reactor::CompanionReactorConfig::default(),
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
                    // 大脑网关子进程同步 kill（reliability 2.1，不留孤儿）。
                    brain_bridge_for_exit.shutdown_sync();
                }
            }
        });
}
