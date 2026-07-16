//! Tauri 命令 + 流式交付（对应 design 第四节）。
//!
//! 用 Tauri 2 的 `ipc::Channel` 做无损流式（点对点，不丢）：
//!   - `ChatStreamEvent` 是 Rust↔前端手工对齐的类型（Phase 1 不上 ts-rs）。
//!   - `send_chat_message` 调 `BrainBridge::send_prompt`（`RpcEvent::Delta/End/
//!     Error` 语义清晰，多了个 `Configured` 分支需要忽略），把每个 `Delta` 经 Channel
//!     发给前端，`Done`/`Error` 结束。同时把用户消息 + 助手回复 publish 到 EventBus
//!     （供未来模块订阅）。
//!
//! 阶段2a 追加：感知 bridge（订阅 bus 的 `WindowFocused` → emit `perception-update` 给前端，
//! 只发 UI 安全字段）+ `set_perception_paused` 命令（翻转共享的 paused 标志）。

use crate::brain_bridge::{BrainBridge, ChatMessage, RpcEvent};
use crate::event_bus::{ChatMessageData, ChatRole, Event, EventBus, Scene};
use crate::memory::session::SharedSession;
use crate::memory::store::Turn;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::Emitter;
use tauri::ipc::Channel;

/// 流式对话事件（经 Tauri `ipc::Channel` 发给前端，**点对点无损**）。
///
/// 序列化 tag = `kind`，camelCase：`{"kind":"delta","text":"..."}` /
/// `{"kind":"done"}` / `{"kind":"error","message":"..."}`。前端 TS 类型见 `src/types.ts`。
///
/// `Deserialize` 只供测试用（`commands::tests` 反序列化 `Channel::new` 回调收到的 JSON，
/// 验证真实的序列化往返，而不是绕过序列化直接比较 Rust 值）——前端消费的是 TS 类型，
/// 不需要 Rust 侧反序列化，加这个 derive 纯粹是测试基建，不影响生产路径。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatStreamEvent {
    Delta { text: String },
    Done,
    Error { message: String },
}

/// 应用级共享状态（经 `tauri::Builder::manage` 注入）。
pub struct AppState {
    pub bus: EventBus,
    /// 通用大脑网关。`send_chat_message` 经由此桥发送提示词并接收流式回复。
    pub brain_bridge: BrainBridge,
    /// 感知暂停标志（perception 任务与 `set_perception_paused` 命令共享）。
    pub paused: Arc<AtomicBool>,
    /// 记忆子系统：ConversationSession（热区窗口 + 摘要 + 持久化）。
    pub session: SharedSession,
}

/// 感知更新前端载荷（Tauri 事件 `perception-update`，**UI 安全**）。
///
/// 只发 UI 需要的、非敏感的字段——**不发 title、不发 exe_path**（reliability 2.5 最小暴露）。
/// serde camelCase 对齐前端 `src/types.ts` 的 `PerceptionUpdate`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionUpdatePayload {
    pub process_name: String,
    pub scene: Scene,
    /// 命中敏感黑名单时 true（前端显示"敏感窗口已隐藏"，并隐藏 process_name）。
    pub blocked: bool,
}

/// 屏幕捕获前端载荷（Tauri 事件 `screen-captured`，**UI 安全，不含 image**）。
///
/// 阶段2b：只发"已捕获"这个事实 + 关联窗口上下文，image_base64 只留在 bus（内部可信通道），
/// 绝不发前端（隐私 + 体积，见 design 4.6）。serde camelCase 对齐前端 `src/types.ts` 的
/// `ScreenCaptured`（与 `PerceptionUpdatePayload` 同一套大小写范式，避免同组件两套风格）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCapturedPayload {
    pub process_name: String,
    pub scene: Scene,
    /// Unix 秒（`SystemTime::now()` → `UNIX_EPOCH` 差值）。
    pub captured_at: i64,
}

/// 发送一条对话消息，经大脑网关（`brain_bridge`）流式回复。
///
/// 对应 PRD AC「端到端：UI 输入文字，流式回复逐字显示」（引擎从 Pi 换成通用大脑网关后
/// 验收标准不变，只是驱动方换了——`07-16-brain-bridge-gateway` 阶段4）。
#[tauri::command]
pub async fn send_chat_message(
    state: tauri::State<'_, AppState>,
    message: String,
    on_event: Channel<ChatStreamEvent>,
) -> Result<(), String> {
    send_chat_message_impl(&state, message, on_event).await
}

/// 纯函数实现（不依赖 `tauri::State`），供集成测试直接调用——`Channel<ChatStreamEvent>`
/// 本身可以脱离真实 webview 用 `Channel::new(closure)` 构造，测试因此可以驱动完整的
/// 命令层代码路径（而不只是测 `BrainBridge` 本身，那部分已在阶段2/3验证过）。
async fn send_chat_message_impl(
    state: &AppState,
    message: String,
    on_event: Channel<ChatStreamEvent>,
) -> Result<(), String> {
    let bus = state.bus.clone();
    let bridge = state.brain_bridge.clone();

    // 用户消息 publish 到事件总线（供未来模块订阅；Phase 1 best-effort）。
    bus.publish(Event::ChatMessage(ChatMessageData {
        role: ChatRole::User,
        text: message.clone(),
    }));

    // 从记忆子系统组装上下文（摘要 + 热区原文 + 当前消息）。
    let messages = {
        let session = state.session.lock().await;
        session.build_messages(&message)
    };
    let mut rx = bridge
        .send_prompt(&messages)
        .await
        .map_err(|e| {
            // 启动/发送失败：经 Channel 通知前端，同时把错误字符串作为命令返回值。
            let msg = e.to_string();
            let _ = on_event.send(ChatStreamEvent::Error {
                message: msg.clone(),
            });
            msg
        })?;

    let mut assistant_text = String::new();
    while let Some(ev) = rx.recv().await {
        match ev {
            RpcEvent::Delta(t) => {
                assistant_text.push_str(&t);
                on_event
                    .send(ChatStreamEvent::Delta { text: t })
                    .map_err(|e| e.to_string())?;
            }
            RpcEvent::End => {
                on_event
                    .send(ChatStreamEvent::Done)
                    .map_err(|e| e.to_string())?;
                break;
            }
            RpcEvent::Error(m) => {
                on_event
                    .send(ChatStreamEvent::Error { message: m })
                    .map_err(|e| e.to_string())?;
                break;
            }
            RpcEvent::Configured => {
                // 见 `brain_bridge::sidecar::send_prompt` 的说明：`configure()` 热更新
                // 不走 prompt 序列化锁，它的确认消息可能与本轮对话的事件流交错到达，
                // 忽略即可，不影响 delta/end 的正常转发。
                continue;
            }
        }
    }

    // 助手回复 publish 到事件总线（best-effort）。
    if !assistant_text.is_empty() {
        bus.publish(Event::ChatMessage(ChatMessageData {
            role: ChatRole::Assistant,
            text: assistant_text.clone(),
        }));

        // 持久化 + 更新热区 + 可能触发增量摘要。
        // 失败不阻塞用户对话——log warn 即可。
        let mut session = state.session.lock().await;
        if let Err(e) = session.add_turn(&bridge, &message, &assistant_text).await {
            tracing::warn!(error = %e, "failed to persist conversation turn");
        }
    }

    Ok(())
}

/// 获取对话历史（供前端启动时加载）。
#[tauri::command]
pub async fn get_conversation_history(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<Turn>, String> {
    let session = state.session.lock().await;
    session
        .get_history()
        .await
        .map_err(|e| e.to_string())
}

/// 设置感知暂停/恢复。
///
/// 翻转 `AppState.paused`（perception 任务循环里读取），前端按钮调用。
/// 命令本身不 emit——前端在按钮点击时乐观翻转本地 `paused` 状态，perception 在恢复后
/// 继续发 `perception-update`（载荷里的 `paused` 字段也始终从 AppState 取，保持一致）。
#[tauri::command]
pub fn set_perception_paused(state: tauri::State<'_, AppState>, paused: bool) {
    state.paused.store(paused, Ordering::SeqCst);
    tracing::info!(paused, "perception paused state changed");
}

/// 感知 bridge：订阅 bus → 收 `WindowFocused` → emit `perception-update` 给前端。
///
/// 这是 async 任务主体（不内部 spawn，由 `lib.rs` 经 `tauri::async_runtime::spawn` 起动）。
///
/// **`paused` 不进载荷**：暂停是前端按钮的本地状态（按钮是唯一 toggler），
/// 若随感知事件回灌会与按钮乐观翻转竞态（点按钮→应用获焦→hook 触发 perception-update
/// 带旧 paused→覆盖按钮刚设的值）。Rust 侧的 `AppState.paused` 仍由 `set_perception_paused`
/// 命令维护，供 perception 任务读取；前端本地跟踪 paused 即可，二者经按钮→invoke 保持一致。
///
/// **隐私**：从 `WindowFocusedData` 只取 process_name / scene / blocked 发给前端，
/// **绝不转发 title / exe_path**（即便它们在 bus 上；黑名单命中时它们本来就是空的）。
pub async fn run_perception_bridge(app: tauri::AppHandle, bus: EventBus) {
    let mut rx = bus.subscribe();
    while let Ok(event) = rx.recv().await {
        if let Event::WindowFocused(d) = event {
            let payload = PerceptionUpdatePayload {
                process_name: d.process_name,
                scene: d.scene,
                blocked: d.blocked,
            };
            // emit 失败（前端没监听/已关闭）属于预期，静默忽略。
            let _ = app.emit("perception-update", payload);
        }
    }
}

/// 屏幕捕获 bridge：订阅 bus → 收 `ScreenPerceived` → emit `screen-captured` 给前端。
///
/// 复用 2a `run_perception_bridge` 的模式（各自订阅 bus，互不干扰，见 design 4.6）。
///
/// **隐私**：只转发 process_name / scene / captured_at，**绝不转发 image_base64**——
/// image 只服务未来 Rust 模块（阶段3 视觉理解），bus 是内部可信通道，前端不需要也不该看到。
pub async fn run_screen_captured_bridge(app: tauri::AppHandle, bus: EventBus) {
    let mut rx = bus.subscribe();
    while let Ok(event) = rx.recv().await {
        if let Event::ScreenPerceived(d) = event {
            let captured_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let payload = ScreenCapturedPayload {
                process_name: d.process_name,
                scene: d.scene,
                captured_at,
            };
            // emit 失败（前端没监听/已关闭）属于预期，静默忽略。
            let _ = app.emit("screen-captured", payload);
        }
    }
}

/// 大脑设置面板载荷（Tauri 命令 `get_brain_settings` 的返回值）。
///
/// **不含 apiKey 明文**——`has_api_key` 只告知"是否已设置"，前端据此展示
/// "已设置"/"未设置"，绝不回显密钥内容或末几位（比 design.md「四、」最初设想的
/// "显示末4位掩码"更保守——本实现选择完全不回显，末4位掩码不是必需能力，
/// 少一处密钥相关的展示面就少一分泄露风险）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainSettingsPayload {
    pub base_url: String,
    pub model: String,
    pub provider: String,
    pub has_api_key: bool,
}

/// 读取当前大脑网关配置（供设置面板打开时回显）。
#[tauri::command]
pub fn get_brain_settings(state: tauri::State<'_, AppState>) -> Result<BrainSettingsPayload, String> {
    get_brain_settings_impl(&state)
}

/// 纯函数实现（不依赖 `tauri::State`），供单元/集成测试直接调用，绕开需要真实
/// Tauri runtime 才能构造 `State<'_, T>` 的限制。
fn get_brain_settings_impl(state: &AppState) -> Result<BrainSettingsPayload, String> {
    let config = state.brain_bridge.current_config();
    // credential store 故障时保守报"未设置"，不阻塞设置面板展示——真实故障原因
    // 已在 `credentials`/`sidecar` 内部记录日志，这里不需要把错误细节暴露给 UI。
    let has_api_key = crate::brain_bridge::has_api_key().unwrap_or(false);
    Ok(BrainSettingsPayload {
        base_url: config.base_url,
        model: config.model,
        provider: config.provider,
        has_api_key,
    })
}

/// 保存大脑网关设置。
///
/// - `base_url`/`model`/`provider` 任一有值：走 `configure()` 热更新（不重启子进程，
///   若子进程当前存活会立即生效），并持久化到本地 JSON 配置文件（`brain_bridge::config`），
///   保证下次启动应用仍生效。
/// - `api_key` 有值（非空字符串）：写入系统安全存储（Windows Credential Manager），
///   随后触发 `force_respawn()`——密钥变更必须让子进程用新环境变量重新 spawn，
///   仅热更新内存配置对已运行的子进程不生效（design.md 四、的安全边界）。
/// - 清空密钥请用 `clear_brain_api_key` 命令，不通过传空字符串表达（避免"用户没填"
///   和"用户主动清空"这两种前端语义混淆导致误删）。
#[tauri::command]
pub async fn save_brain_settings(
    state: tauri::State<'_, AppState>,
    base_url: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    api_key: Option<String>,
) -> Result<(), String> {
    save_brain_settings_impl(&state, base_url, model, provider, api_key).await
}

async fn save_brain_settings_impl(
    state: &AppState,
    base_url: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    api_key: Option<String>,
) -> Result<(), String> {
    let bridge = state.brain_bridge.clone();

    if base_url.is_some() || model.is_some() || provider.is_some() {
        bridge
            .configure(base_url, model, provider)
            .await
            .map_err(|e| e.to_string())?;
        // 持久化非敏感字段——configure() 只更新内存 + 热切活着的子进程，
        // 不落盘；不持久化的话下次启动应用又会读回旧配置，"保存"就名不副实了。
        let current = bridge.current_config();
        crate::brain_bridge::config::save(&current).map_err(|e| e.to_string())?;
    }

    if let Some(key) = api_key {
        if !key.is_empty() {
            crate::brain_bridge::set_api_key(&key).map_err(|e| e.to_string())?;
            bridge.force_respawn().await.map_err(|e| e.to_string())?;
        }
    }

    Ok(())
}

/// 清除已保存的密钥（设置面板"清除密钥"按钮），随后触发 respawn 让子进程
/// 在无鉴权模式下重新连接（本地端点场景下这是合法状态，见 design.md 「四、」）。
#[tauri::command]
pub async fn clear_brain_api_key(state: tauri::State<'_, AppState>) -> Result<(), String> {
    clear_brain_api_key_impl(&state).await
}

async fn clear_brain_api_key_impl(state: &AppState) -> Result<(), String> {
    crate::brain_bridge::delete_api_key().map_err(|e| e.to_string())?;
    state
        .brain_bridge
        .force_respawn()
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ───────────────────────── 集成测试：真实调用命令层实现，不只测编译通过 ─────────────────────────
//
// 标 `#[ignore]`：会真的读写 Windows Credential Manager + 起网关子进程 + 打 mock 服务
//（需先手动起 research/spike-pkg 里的 mock-cloud.mjs，见 gateway-spike.md），
// 不适合无人值守 CI/常规 `cargo test` 默认跑。手动跑：
//   cargo test --lib commands::tests -- --ignored --nocapture

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain_bridge::{BrainBridge, BrainConfig};
    use crate::event_bus::EventBus;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    fn gateway_script_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("brain_bridge")
            .join("gateway")
            .join("gateway.mjs")
    }

    /// 构造一个可测试的 `AppState`（内存数据库，不落盘）。
    async fn test_app_state(brain_bridge: BrainBridge) -> AppState {
        let store = Arc::new(
            crate::memory::store::MemoryStore::open_in_memory()
                .await
                .expect("failed to open in-memory test db"),
        );
        let session = Arc::new(tokio::sync::Mutex::new(
            crate::memory::session::ConversationSession::load(
                store,
                "default",
                crate::memory::session::SessionConfig::default(),
            )
            .await
            .expect("failed to load test session"),
        ));
        AppState {
            bus: EventBus::new(),
            brain_bridge,
            paused: Arc::new(AtomicBool::new(false)),
            session,
        }
    }

    /// 端到端：`get_brain_settings_impl` 应该正确回显 `BrainBridge` 当前持有的配置，
    /// 且不因 credential store 里没有密钥而报错（回显 `has_api_key: false`）。
    #[tokio::test]
    async fn get_brain_settings_impl_reflects_current_config() {
        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);
        let state = test_app_state(bridge).await;

        let settings = get_brain_settings_impl(&state).expect("should succeed");
        assert_eq!(settings.base_url, "http://127.0.0.1:4001/v1");
        assert_eq!(settings.model, "cloud-mock-model");
        assert_eq!(settings.provider, "openai-compatible");
        // 不断言 has_api_key 的具体值——取决于开发者本机 credential store 是否恰好
        // 存过这个测试用的 SERVICE_NAME/KEY_ACCOUNT（生产命名空间），断言"能拿到值
        // 不报错"即可，不断言具体布尔值，避免测试结果依赖本机历史状态。

        state.brain_bridge.shutdown_sync();
    }

    /// 端到端：`save_brain_settings_impl` 传 baseUrl/model 应该走 `configure()` 热切
    /// （不重启子进程）且落盘持久化——落盘这一步会真的写 `%APPDATA%`，测试结束后清理。
    ///
    /// 需要先手动起 `research/spike-pkg/mock-cloud.mjs`（监听 4001）+
    /// `mock-local.mjs`（监听 4002）。
    #[tokio::test]
    #[ignore]
    async fn save_brain_settings_impl_hot_swaps_and_persists() {
        if std::env::var_os("BRAIN_API_KEY").is_none() {
            eprintln!("[live] BRAIN_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("aihelper_lib=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();

        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);
        let state = test_app_state(bridge).await;

        // 起一轮，确保子进程真的存活（否则 configure() 只更新内存，验证不到"热切"）。
        // fail-fast：收到 Error 立刻 panic 并带上错误内容，不能只等 End、
        // 让第一轮的真实失败被悄悄吞掉，导致后面断言报出无关的误导性信息
        // （早期草稿踩过这个坑：第一轮因缺 BRAIN_API_KEY 而 401，但循环没处理
        // Error 分支，导致失败原因显示成"第二轮没切换成功"而非真正的根因）。
        let mut rx = state
            .brain_bridge
            .send_prompt(&[crate::brain_bridge::ChatMessage::user("hi")])
            .await
            .expect("initial send_prompt should succeed");
        loop {
            match rx.recv().await {
                Some(crate::brain_bridge::RpcEvent::End) => break,
                Some(crate::brain_bridge::RpcEvent::Error(m)) => {
                    panic!("initial round errored (check BRAIN_API_KEY / mock-cloud.mjs running): {m}")
                }
                Some(_) => continue,
                None => panic!("initial round stream ended without End or Error"),
            }
        }

        let pid_before = {
            // 借道 current_config 触发不了 pid 读取，直接调用命令层实现即可，
            // pid 比对逻辑已在 brain_bridge::sidecar 的 live test 里验证过，
            // 这里只需确认 save_brain_settings_impl 调用链路本身可用。
            state.brain_bridge.current_config()
        };
        assert_eq!(pid_before.base_url, "http://127.0.0.1:4001/v1");

        // 走命令层实现，切到本地 mock（4002）。
        save_brain_settings_impl(
            &state,
            Some("http://127.0.0.1:4002/v1".to_string()),
            Some("local-mock-model".to_string()),
            None,
            None,
        )
        .await
        .expect("save_brain_settings_impl should succeed");

        // 验证内存配置确实更新了。
        let updated = state.brain_bridge.current_config();
        assert_eq!(updated.base_url, "http://127.0.0.1:4002/v1");
        assert_eq!(updated.model, "local-mock-model");

        // 验证下一轮对话确实命中了新端点（本地 mock 返回固定文案）。
        let mut rx2 = state
            .brain_bridge
            .send_prompt(&[crate::brain_bridge::ChatMessage::user("hi again")])
            .await
            .expect("send_prompt after save_brain_settings_impl should succeed");
        let mut reply = String::new();
        while let Some(ev) = rx2.recv().await {
            match ev {
                crate::brain_bridge::RpcEvent::Delta(t) => reply.push_str(&t),
                crate::brain_bridge::RpcEvent::End => break,
                crate::brain_bridge::RpcEvent::Error(m) => panic!("errored: {m}"),
                crate::brain_bridge::RpcEvent::Configured => {}
            }
        }
        assert_eq!(
            reply, "我是本地 mock模型。",
            "save_brain_settings_impl should have hot-swapped to local mock, got: {reply}"
        );

        // 验证落盘：直接读 config::load()，确认写的是这次改的值。
        let persisted = crate::brain_bridge::config::load().expect("config file should exist after save");
        assert_eq!(persisted.base_url, "http://127.0.0.1:4002/v1");
        assert_eq!(persisted.model, "local-mock-model");

        state.brain_bridge.shutdown_sync();

        // 清理测试写下的落盘文件，不留污染。
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let path = PathBuf::from(appdata).join("aihelper").join("brain-config.json");
            let _ = std::fs::remove_file(path);
        }
    }

    /// 端到端：`send_chat_message_impl` 驱动完整命令层代码路径——不只测 `BrainBridge`
    /// 本身（阶段2已验证过），而是验证「用户输入文字 → Tauri 命令 → brain_bridge →
    /// 网关子进程 → mock 服务 → 流式 delta 经 Channel 传回 → EventBus 收到完整对话记录」
    /// 这整条链路，对应 implement.md 阶段4 的验收点（GUI 不可自动化操作，改用这条更扎实
    /// 的路径：`Channel::new(closure)` 可以脱离真实 webview 构造，驱动真实的命令函数体）。
    ///
    /// 需要先手动起 `research/spike-pkg/mock-cloud.mjs`（监听 4001，带鉴权）+
    /// 设置 `BRAIN_API_KEY=cloud-fake-key-123`。
    #[tokio::test]
    #[ignore]
    async fn send_chat_message_impl_streams_end_to_end_via_brain_bridge() {
        if std::env::var_os("BRAIN_API_KEY").is_none() {
            eprintln!("[live] BRAIN_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("aihelper_lib=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();

        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);
        let state = test_app_state(bridge).await;

        // 订阅 EventBus，验证 send_chat_message_impl 确实 publish 了用户消息 + 助手回复
        // （这是 BrainBridge 单独测试覆盖不到的部分——EventBus 集成是 commands.rs 自己的职责）。
        let mut bus_rx = state.bus.subscribe();

        // Channel::new 接受一个处理每条消息的闭包，脱离真实 webview 也能构造——
        // 这让我们能在纯 Rust 测试里驱动真实的 `#[tauri::command]` 函数体。
        let received: Arc<std::sync::Mutex<Vec<ChatStreamEvent>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let received_for_closure = received.clone();
        let channel = Channel::new(move |event| {
            // InvokeResponseBody -> 反序列化回 ChatStreamEvent，验证真实的序列化往返
            // （而不是绕过序列化直接比较 Rust 值），贴近真实 IPC 传输会做的事。
            if let tauri::ipc::InvokeResponseBody::Json(json) = &event {
                if let Ok(parsed) = serde_json::from_str::<ChatStreamEvent>(json) {
                    received_for_closure.lock().unwrap().push(parsed);
                }
            }
            Ok(())
        });

        send_chat_message_impl(&state, "hi from test".to_string(), channel)
            .await
            .expect("send_chat_message_impl should succeed");

        let events = received.lock().unwrap().clone();
        eprintln!("[live] received events: {events:?}");

        // 至少一个 Delta，最后一个是 Done。
        assert!(
            events.iter().any(|e| matches!(e, ChatStreamEvent::Delta { .. })),
            "should have received at least one Delta event, got: {events:?}"
        );
        assert!(
            matches!(events.last(), Some(ChatStreamEvent::Done)),
            "last event should be Done, got: {events:?}"
        );

        // 拼接所有 Delta 的文本，应该等于云端 mock 的固定回复。
        let full_text: String = events
            .iter()
            .filter_map(|e| match e {
                ChatStreamEvent::Delta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(full_text, "你好，我是云端 mock。");

        // 验证 EventBus 确实收到了用户消息 + 助手回复（超时保护，避免 bus 无消息时无限等待）。
        let user_msg = tokio::time::timeout(std::time::Duration::from_secs(2), bus_rx.recv())
            .await
            .expect("should receive user message event within timeout")
            .expect("bus recv should not error");
        match user_msg {
            crate::event_bus::Event::ChatMessage(d) => {
                assert_eq!(d.text, "hi from test");
            }
            other => panic!("expected ChatMessage, got: {other:?}"),
        }
        let assistant_msg = tokio::time::timeout(std::time::Duration::from_secs(2), bus_rx.recv())
            .await
            .expect("should receive assistant message event within timeout")
            .expect("bus recv should not error");
        match assistant_msg {
            crate::event_bus::Event::ChatMessage(d) => {
                assert_eq!(d.text, "你好，我是云端 mock。");
            }
            other => panic!("expected ChatMessage, got: {other:?}"),
        }

        state.brain_bridge.shutdown_sync();
    }
}
