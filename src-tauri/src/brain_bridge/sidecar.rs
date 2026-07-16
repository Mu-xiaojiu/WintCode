//! brain_bridge 子进程生命周期管理 + `BrainBridge` 门面。
//!
//! 职责（对应 design.md）：
//!   - **lazy 启动**：首次 `send_prompt` 才起网关（避免开了 app 不聊天也常驻 node）。
//!   - **进程健康监控 + 退避重启**：reader 检测到 stdout EOF（进程退出）→ 标记死亡，
//!     下次 `ensure_started` 按指数退避重启，避免崩溃循环刷屏（沿用 Pi 时代的策略）。
//!   - **非敏感配置热更新**：`configure()` 更新 baseUrl/model/provider，若网关正存活则
//!     额外发一条 `configure` JSONL 消息热切，**不重启子进程**（design.md 三、四）。
//!   - **密钥变更 respawn**：`force_respawn()` 主动杀掉当前子进程，下次 `ensure_started`
//!     用最新的环境变量重新 spawn——**是这个轻量网关子进程重开一次，不是重启整个应用**
//!     （design.md 四、3）。
//!   - **app 退出主动 kill**：`shutdown_sync()`，不留孤儿。
//!   - **串行 prompt**：内部 `prompt_lock` 保证同一时刻只有一轮对话。
//!
//! ## 凭据安全（Phase 2 范围，design.md 「四、」候选A的 keyring 部分留给 Phase 3）
//! `BRAIN_API_KEY` 在 Rust 端**只做存在性检查**（`env::var_os`），其值由父进程环境
//! 自动继承给网关子进程（`tokio::process::Command` 默认继承父进程完整环境，
//! 不需要显式 `.env()` 传递）；Rust 端从不读取 key 的值、不写配置、不打日志。
//! 与 Pi 时代的**唯一差异**：Pi 强制要求 `GLM_API_KEY` 必须存在（`Err` 中止 spawn），
//! brain_bridge **不强制**——本地无鉴权端点是设计里明确支持的场景（design.md 验证过），
//! 缺 key 只记一条 debug 日志，不阻止 spawn。
//!
//! Phase 3（设置面板+系统安全存储）落地后，若密钥来源从"用户手动设 OS 环境变量"改成
//! "UI 里粘贴、Rust 转存 keyring、spawn 前读一次显式传给子进程 env"，只需要改
//! `spawn_gateway` 内部获取 key 的方式，不影响本文件其余生命周期管理逻辑。

use crate::brain_bridge::{protocol::RpcEvent, rpc_client};
use crate::error::{AppError, Result};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, Mutex, OwnedMutexGuard};

use super::protocol::ChatMessage;

/// 稳定运行超过该阈值后，重置 backoff 计数。
const UPTIME_BACKOFF_RESET: Duration = Duration::from_secs(30);
/// backoff 上限。
const BACKOFF_CAP_SECS: u64 = 30;

/// 大脑网关的可热更新配置（baseUrl/model/provider）。**不含 apiKey**——密钥永远只经
/// 环境变量流转，不进这个结构体（design.md 四、的安全边界）。
#[derive(Debug, Clone)]
pub struct BrainConfig {
    pub base_url: String,
    pub model: String,
    /// 目前只有 `"openai-compatible"` 有实现（见 gateway.mjs），其余值会在网关侧
    /// 被拒绝（`error` 消息），不做静默 fallback。
    pub provider: String,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            model: String::new(),
            provider: "openai-compatible".to_string(),
        }
    }
}

/// BrainBridge 门面：clone 友好（内部全 `Arc`）。
#[derive(Clone)]
pub struct BrainBridge {
    inner: Arc<Inner>,
}

struct Inner {
    /// 网关脚本的绝对路径（`node <gateway_script>`）。启动后不再变化——路径不是
    /// 用户可热切的配置项，是内部实现细节（对齐 Pi 时代 `extension_path` 的定位）。
    gateway_script: PathBuf,
    /// 当前期望的配置（baseUrl/model/provider）。每次 spawn/respawn 都从这里读取，
    /// `configure()` 更新它；用同步 Mutex 是因为读写都很快，不需要跨 await 持有。
    config: StdMutex<BrainConfig>,
    /// 当前网关进程的会话句柄；`None` = 未启动 / 已死亡待重启。
    session: Mutex<Option<Session>>,
    /// 当前子进程句柄，放同步 Mutex 里，供 `shutdown_sync()`/`force_respawn()` 直接 kill。
    child_slot: Arc<StdMutex<Option<Child>>>,
    /// 序列化 prompt（同一时刻只处理一轮对话）。
    prompt_lock: Arc<Mutex<()>>,
    /// 触发优雅关闭。
    shutdown: Arc<AtomicBool>,
    /// `force_respawn()` 主动杀进程前置位——reader task 据此判断这次退出是"主动重启"
    /// 还是"崩溃"，避免主动重启被误计入 `restart_count`（进而触发不必要的退避睡眠）。
    /// reader task 消费一次后自动清零（见 `ensure_started` 里 spawn reader 处的说明）。
    intentional_respawn: Arc<AtomicBool>,
    /// 连续崩溃重启计数（供 backoff）。
    restart_count: Arc<AtomicU32>,
}

struct Session {
    stdin: ChildStdin,
    /// reader task 的事件流。跨多轮 prompt 复用（网关进程常驻）。
    rx: mpsc::Receiver<RpcEvent>,
    /// reader task 在 stdout EOF 后置 false；供 `ensure_started` 判断是否需重启。
    alive: Arc<AtomicBool>,
    /// reader task 句柄（保留以防意外取消）。
    _reader: tokio::task::JoinHandle<()>,
    started_at: Instant,
}

impl BrainBridge {
    pub fn new(gateway_script: PathBuf, config: BrainConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                gateway_script,
                config: StdMutex::new(config),
                session: Mutex::new(None),
                child_slot: Arc::new(StdMutex::new(None)),
                prompt_lock: Arc::new(Mutex::new(())),
                shutdown: Arc::new(AtomicBool::new(false)),
                intentional_respawn: Arc::new(AtomicBool::new(false)),
                restart_count: Arc::new(AtomicU32::new(0)),
            }),
        }
    }

    /// 确保网关已启动（lazy）。已启动且存活则直接返回；死亡则按 backoff 重启。
    pub async fn ensure_started(&self) -> Result<()> {
        let mut guard = self.inner.session.lock().await;

        if let Some(session) = guard.as_ref() {
            if session.alive.load(Ordering::SeqCst) {
                if session.started_at.elapsed() > UPTIME_BACKOFF_RESET {
                    self.inner.restart_count.store(0, Ordering::SeqCst);
                }
                return Ok(());
            }
            let dead = guard.take().expect("session was Some");
            tracing::warn!(uptime = ?dead.started_at.elapsed(), "brain gateway session is dead, will restart");
            let _old_child = self.inner.child_slot.lock().unwrap().take();
        }

        self.backoff_sleep().await;

        let config = self.inner.config.lock().unwrap().clone();
        let (stdin, stdout, child) = spawn_gateway(&config, &self.inner.gateway_script)?;
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel::<RpcEvent>(64);

        let alive_for_reader = alive.clone();
        let restart_count = self.inner.restart_count.clone();
        let shutdown = self.inner.shutdown.clone();
        let intentional_respawn = self.inner.intentional_respawn.clone();
        let reader = tokio::spawn(async move {
            rpc_client::run_reader(stdout, tx).await;
            alive_for_reader.store(false, Ordering::SeqCst);
            // `swap(false)`：读取"这次退出是否主动重启触发"的同时清零，供下一次真实
            // 崩溃仍能被正确计数（不会被这次消费掉的标志误伤）。
            let was_intentional = intentional_respawn.swap(false, Ordering::SeqCst);
            if shutdown.load(Ordering::SeqCst) {
                tracing::info!("brain gateway exited during shutdown");
            } else if was_intentional {
                tracing::info!("brain gateway exited due to intentional respawn (not counted as a crash)");
            } else {
                let n = restart_count.fetch_add(1, Ordering::SeqCst) + 1;
                tracing::warn!(
                    restarts = n,
                    "brain gateway exited; will back off before next restart"
                );
            }
        });

        *self.inner.child_slot.lock().unwrap() = Some(child);

        *guard = Some(Session {
            stdin,
            rx,
            alive,
            _reader: reader,
            started_at: Instant::now(),
        });
        tracing::info!(
            base_url = %config.base_url,
            model = %config.model,
            provider = %config.provider,
            "brain gateway started"
        );
        Ok(())
    }

    /// 发送一轮对话，返回一个事件流（`Delta`/`End`/`Error`，流结束即关闭）。
    ///
    /// `messages` 是已经拼好的上下文（记忆子系统负责组装滑动窗口/摘要，本模块不关心
    /// 这些消息从哪来），见 design.md 「六、」。
    pub async fn send_prompt(&self, messages: &[ChatMessage]) -> Result<mpsc::Receiver<RpcEvent>> {
        let prompt_guard = self.inner.prompt_lock.clone().lock_owned().await;
        self.ensure_started().await?;

        {
            let mut g = self.inner.session.lock().await;
            let Some(session) = g.as_mut() else {
                return Err(AppError::Rpc("brain gateway session not available".into()));
            };
            rpc_client::write_prompt(&mut session.stdin, messages).await?;
        }

        let (out_tx, out_rx) = mpsc::channel::<RpcEvent>(64);
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _prompt_guard: OwnedMutexGuard<()> = prompt_guard;
            loop {
                let next = {
                    let mut g = inner.session.lock().await;
                    match g.as_mut() {
                        Some(session) => session.rx.recv().await,
                        None => None,
                    }
                };
                match next {
                    Some(RpcEvent::Delta(t)) => {
                        if out_tx.send(RpcEvent::Delta(t)).await.is_err() {
                            break;
                        }
                    }
                    Some(RpcEvent::End) => {
                        let _ = out_tx.send(RpcEvent::End).await;
                        break;
                    }
                    Some(RpcEvent::Error(m)) => {
                        let _ = out_tx.send(RpcEvent::Error(m)).await;
                        break;
                    }
                    Some(RpcEvent::Configured) => {
                        // 忽略：`configure()` 热更新不走 prompt_lock 序列化（design.md 的
                        // 已知取舍），它的 ack 可能与本轮 prompt 的 delta/end 时序交错
                        // 到达同一个共享 rx。不转发给外部调用者，继续等下一个事件。
                        continue;
                    }
                    None => {
                        tracing::warn!("brain gateway event stream closed mid-prompt (process exited)");
                        let _ = out_tx
                            .send(RpcEvent::Error("brain gateway process ended unexpectedly".into()))
                            .await;
                        break;
                    }
                }
            }
        });

        Ok(out_rx)
    }

    /// 热更新非敏感配置（baseUrl/model/provider）。
    ///
    /// - 更新内部保存的期望配置（供未来 spawn/respawn 使用）。
    /// - 若网关当前存活，额外发一条 `configure` JSONL 消息，让它立即生效，不重启子进程。
    /// - **不接受 apiKey**——密钥变更请用 `force_respawn()`（design.md 四、的安全边界）。
    ///
    /// **已知取舍**：这条不走 `prompt_lock` 序列化（配置变更希望尽快生效，不想排队等
    /// 当前这轮对话流式完才能改），代价是网关侧的 `configured` 确认可能与正在进行的
    /// 某轮 prompt 的 delta/end 时序交错——`send_prompt` 的转发循环已经把 `Configured`
    /// 过滤掉，不会污染外部调用者看到的流，见上面 `send_prompt` 的说明。
    pub async fn configure(
        &self,
        base_url: Option<String>,
        model: Option<String>,
        provider: Option<String>,
    ) -> Result<()> {
        {
            let mut cfg = self.inner.config.lock().unwrap();
            if let Some(b) = &base_url {
                cfg.base_url = b.clone();
            }
            if let Some(m) = &model {
                cfg.model = m.clone();
            }
            if let Some(p) = &provider {
                cfg.provider = p.clone();
            }
        }

        let mut guard = self.inner.session.lock().await;
        if let Some(session) = guard.as_mut() {
            if session.alive.load(Ordering::SeqCst) {
                rpc_client::write_configure(&mut session.stdin, base_url, model, provider).await?;
            }
        }
        Ok(())
    }

    /// 只读当前配置快照（供设置面板"打开时回显当前值"）。**不含 apiKey**——
    /// `BrainConfig` 结构体本身就没有密钥字段，调用方要查密钥状态用
    /// `credentials::has_api_key()`。
    pub fn current_config(&self) -> BrainConfig {
        self.inner.config.lock().unwrap().clone()
    }

    /// 密钥变更触发的**主动** respawn（区别于崩溃触发的被动重启）。
    ///
    /// 杀掉当前子进程，不经过退避等待（这是配置变更主动触发的，不是崩溃，不该被
    /// backoff 惩罚——`restart_count` 显式清零），下次 `send_prompt` 调 `ensure_started`
    /// 会立即重新 spawn，读取最新的环境变量（含新密钥，由调用方在此之前设置好）。
    ///
    /// **respawn ≠ 重启应用**：只是这个轻量网关子进程重开一次，Rust 主进程、UI、
    /// 对话历史全程不受影响（design.md 四、3）。
    pub async fn force_respawn(&self) -> Result<()> {
        // 必须在 kill 之前置位——reader task 检测到 stdout EOF 后会读这个标志判断
        // "这次退出是主动的还是崩溃"，晚置位会有竞态窗口（kill 信号发出后子进程可能
        // 很快退出，reader 在标志位置位前就已经跑完退出处理逻辑）。
        self.inner.intentional_respawn.store(true, Ordering::SeqCst);

        let mut guard = self.inner.session.lock().await;
        if let Some(_session) = guard.take() {
            tracing::info!("force respawn requested, killing current brain gateway session");
        }
        drop(guard);

        let mut child_guard = self.inner.child_slot.lock().unwrap();
        if let Some(mut child) = child_guard.take() {
            let _ = child.start_kill();
        }
        drop(child_guard);

        // 这是配置触发的主动重启，不是崩溃，不该被 backoff 惩罚。
        self.inner.restart_count.store(0, Ordering::SeqCst);
        Ok(())
    }

    /// 优雅关闭（**同步**）：标记 shutdown 并 kill 子进程，不留孤儿。
    pub fn shutdown_sync(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        let mut slot = self.inner.child_slot.lock().unwrap();
        if let Some(mut child) = slot.take() {
            match child.start_kill() {
                Ok(()) => tracing::info!("brain gateway killed on shutdown"),
                Err(e) => tracing::warn!(error = %e, "failed to kill brain gateway on shutdown"),
            }
        }
    }

    async fn backoff_sleep(&self) {
        let c = self.inner.restart_count.load(Ordering::SeqCst);
        if c == 0 {
            return;
        }
        let exp = (c - 1).min(5);
        let secs = (1u64 << exp).min(BACKOFF_CAP_SECS);
        tracing::warn!(restart_count = c, secs, "backing off before brain gateway restart");
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
}

/// 组装并 spawn `node <gateway_script>` 子进程，返回 stdin/stdout/child 三件套。
///
/// **密钥来源（Phase 3 起）**：优先从系统安全存储（`credentials::get_api_key`，
/// design.md 四、候选A）读取，读到就显式 `.env("BRAIN_API_KEY", ...)` 注入子进程——
/// 读完这个 `String` 只活在本函数调用栈里，不额外持有/不进日志。若安全存储里没有
/// （用户没在设置面板填过），**兜底**回落到检查父进程是否已经设置了 `BRAIN_API_KEY`
/// 环境变量（保留 Pi 时代"手动设 OS 环境变量"这条路径，不强制用户必须走设置面板，
/// 也不破坏已有的手动/测试场景——本模块的 live test 就是这么驱动的）。两者都没有时，
/// 网关会在无鉴权模式下运行，这是本地端点的合法场景，不阻止 spawn。
fn spawn_gateway(config: &BrainConfig, gateway_script: &std::path::Path) -> Result<(ChildStdin, ChildStdout, Child)> {
    let api_key_from_keyring = crate::brain_bridge::credentials::get_api_key()
        .unwrap_or_else(|e| {
            // keyring 后端故障不应该阻止 spawn（本地无鉴权端点仍应可用）——记录警告，
            // 走兜底路径（env var 或无鉴权），不是硬错误。
            tracing::warn!(error = %e, "failed to read api key from credential store, falling back to env var");
            None
        });

    let mut cmd = build_command(config, gateway_script);

    match api_key_from_keyring {
        Some(key) => {
            cmd.env("BRAIN_API_KEY", &key);
            // `key` 在这里离开作用域被 drop——不额外 clone/存储，符合 design.md 四、
            // "spawn 前读一次，读完即用即弃"的安全边界。
        }
        None => {
            if std::env::var_os("BRAIN_API_KEY").is_none() {
                tracing::debug!(
                    "no api key in credential store nor BRAIN_API_KEY env var; gateway will run \
                     without Authorization header (expected for local unauthenticated endpoints)"
                );
            }
            // 不设置 cmd.env("BRAIN_API_KEY", ...)——让子进程按 tokio::process::Command
            // 默认行为继承父进程环境（若父进程恰好设置了 BRAIN_API_KEY，子进程会拿到）。
        }
    }

    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        // stderr 继承到主进程控制台，便于诊断网关启动问题（不含 key）。
        .stderr(std::process::Stdio::inherit());

    tracing::info!(command = %describe_command(config, gateway_script), "spawning brain gateway");

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Spawn(format!("failed to spawn brain gateway: {e}")))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| AppError::Spawn("brain gateway stdin not piped".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::Spawn("brain gateway stdout not piped".into()))?;
    Ok((stdin, stdout, child))
}

/// 组装启动命令。`node` 在 Windows 上是真实的 `.exe`（不像 `npx` 是 `.cmd`），
/// 可以直接 spawn，不需要经 `cmd /c` 包一层。
///
/// baseUrl/model/provider 通过显式 `.env()` 传给子进程——这几项不是敏感信息，
/// 显式传递比"依赖父进程环境变量恰好设置正确"更明确、更适合被 `configure()`/
/// respawn 动态改变。`BRAIN_API_KEY` **不在这里设置**，完全依赖父进程环境继承。
fn build_command(config: &BrainConfig, gateway_script: &std::path::Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("node");
    cmd.arg(gateway_script)
        .env("BRAIN_BASE_URL", &config.base_url)
        .env("BRAIN_MODEL", &config.model)
        .env("BRAIN_PROVIDER", &config.provider);

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// 给日志用的命令描述（**不含 key**——key 从不在参数/env 赋值里出现在这个函数中）。
fn describe_command(config: &BrainConfig, gateway_script: &std::path::Path) -> String {
    format!(
        "node {} (baseUrl={}, model={}, provider={})",
        gateway_script.display(),
        config.base_url,
        config.model,
        config.provider
    )
}

// ───────────────────────── live 集成测试（需真实/mock 网关 + 网络） ─────────────────────────
//
// 标 `#[ignore]`：`cargo test`（不带 --ignored）不跑、不触网/不启子进程。
// 手动跑（先起 research/spike-pkg 里的 mock-cloud.mjs，见 gateway-spike.md）：
//   BRAIN_API_KEY=cloud-fake-key-123 cargo test -- --ignored brain_bridge_live

#[cfg(test)]
mod live_tests {
    use super::*;

    fn gateway_script_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("brain_bridge")
            .join("gateway")
            .join("gateway.mjs")
    }

    /// 端到端：起真实网关子进程，打 mock 云端服务（需手动先启动，见
    /// `.trellis/tasks/07-16-brain-bridge-gateway/research/spike-pkg/mock-cloud.mjs`），
    /// 断言至少收到一个 Delta + 一个 End。
    #[tokio::test]
    #[ignore]
    async fn brain_bridge_live_prompt_streams_delta_then_end() {
        if std::env::var_os("BRAIN_API_KEY").is_none() {
            eprintln!("[live] BRAIN_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("brain_bridge=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();

        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);
        let mut rx = bridge
            .send_prompt(&[ChatMessage::user("hi")])
            .await
            .expect("send_prompt should start gateway and send");

        let mut got_delta = false;
        let mut got_end = false;
        while let Some(ev) = rx.recv().await {
            eprintln!("[live] event: {ev:?}");
            match ev {
                RpcEvent::Delta(_) => got_delta = true,
                RpcEvent::End => {
                    got_end = true;
                    break;
                }
                RpcEvent::Error(m) => {
                    eprintln!("[live] Error from gateway: {m}");
                    break;
                }
                RpcEvent::Configured => {}
            }
        }
        bridge.shutdown_sync();
        assert!(got_delta, "should have received at least one Delta");
        assert!(got_end, "should have received End");
    }

    /// 验证 `configure()` 热更新：先连云端 mock，收到一轮正常回复后，`configure()`
    /// 切到本地 mock（不同端点），**不调用 `force_respawn`**，直接发下一轮 prompt——
    /// 若热切生效，应该收到本地 mock 的回复内容，且子进程 pid 全程不变（没有重开）。
    #[tokio::test]
    #[ignore]
    async fn brain_bridge_live_configure_hot_swaps_without_restart() {
        if std::env::var_os("BRAIN_API_KEY").is_none() {
            eprintln!("[live] BRAIN_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("brain_bridge=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();

        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);

        let mut rx1 = bridge
            .send_prompt(&[ChatMessage::user("hi")])
            .await
            .expect("first send_prompt should succeed");
        let mut first_reply = String::new();
        while let Some(ev) = rx1.recv().await {
            match ev {
                RpcEvent::Delta(t) => first_reply.push_str(&t),
                RpcEvent::End => break,
                RpcEvent::Error(m) => panic!("first round errored: {m}"),
                RpcEvent::Configured => {}
            }
        }
        eprintln!("[live] first round reply (cloud mock): {first_reply}");
        assert_eq!(
            first_reply, "你好，我是云端 mock。",
            "first round should hit cloud mock exactly, got: {first_reply}"
        );

        let pid_before = {
            let child_guard = bridge.inner.child_slot.lock().unwrap();
            child_guard.as_ref().and_then(|c| c.id())
        };
        eprintln!("[live] pid before configure: {pid_before:?}");

        bridge
            .configure(
                Some("http://127.0.0.1:4002/v1".to_string()),
                Some("local-mock-model".to_string()),
                None,
            )
            .await
            .expect("configure should succeed");

        tokio::time::sleep(Duration::from_millis(100)).await;

        let mut rx2 = bridge
            .send_prompt(&[ChatMessage::user("hi again")])
            .await
            .expect("second send_prompt should succeed");
        let mut second_reply = String::new();
        while let Some(ev) = rx2.recv().await {
            match ev {
                RpcEvent::Delta(t) => second_reply.push_str(&t),
                RpcEvent::End => break,
                RpcEvent::Error(m) => panic!("second round errored: {m}"),
                RpcEvent::Configured => {}
            }
        }
        eprintln!("[live] second round reply (should be local mock): {second_reply}");
        assert_eq!(
            second_reply, "我是本地 mock模型。",
            "second round should hit local mock exactly after configure(), got: {second_reply}"
        );

        let pid_after = {
            let child_guard = bridge.inner.child_slot.lock().unwrap();
            child_guard.as_ref().and_then(|c| c.id())
        };
        eprintln!("[live] pid after configure: {pid_after:?}");
        assert_eq!(
            pid_before, pid_after,
            "configure() must NOT respawn the child process (pid should stay the same)"
        );

        bridge.shutdown_sync();
    }

    /// 验证 `force_respawn()`：与 `configure()` 相反，密钥变更场景下必须真的换一个
    /// 新进程（新 pid），不能只是热更新内存配置——因为新密钥要通过环境变量重新
    /// 传给子进程，环境变量只在 spawn 那一刻生效，无法对已运行的子进程"热改"。
    #[tokio::test]
    #[ignore]
    async fn brain_bridge_live_force_respawn_starts_new_process() {
        if std::env::var_os("BRAIN_API_KEY").is_none() {
            eprintln!("[live] BRAIN_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("brain_bridge=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();

        let config = BrainConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "cloud-mock-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let bridge = BrainBridge::new(gateway_script_path(), config);

        // 先起一轮，确保子进程真的活着。
        let mut rx1 = bridge
            .send_prompt(&[ChatMessage::user("hi")])
            .await
            .expect("first send_prompt should succeed");
        while let Some(ev) = rx1.recv().await {
            if matches!(ev, RpcEvent::End) {
                break;
            }
        }

        let pid_before = {
            let child_guard = bridge.inner.child_slot.lock().unwrap();
            child_guard.as_ref().and_then(|c| c.id())
        };
        eprintln!("[live] pid before force_respawn: {pid_before:?}");
        assert!(pid_before.is_some(), "child should be alive before respawn");

        bridge
            .force_respawn()
            .await
            .expect("force_respawn should succeed");

        // force_respawn 只是杀掉旧进程，下一次 send_prompt 才会触发新 spawn
        // （ensure_started 是 lazy 的），所以这里再发一轮触发新 spawn。
        let mut rx2 = bridge
            .send_prompt(&[ChatMessage::user("hi again")])
            .await
            .expect("send_prompt after force_respawn should succeed");
        let mut second_reply = String::new();
        while let Some(ev) = rx2.recv().await {
            match ev {
                RpcEvent::Delta(t) => second_reply.push_str(&t),
                RpcEvent::End => break,
                RpcEvent::Error(m) => panic!("round after respawn errored: {m}"),
                RpcEvent::Configured => {}
            }
        }
        assert_eq!(
            second_reply, "你好，我是云端 mock。",
            "should still get a valid reply after respawn, got: {second_reply}"
        );

        let pid_after = {
            let child_guard = bridge.inner.child_slot.lock().unwrap();
            child_guard.as_ref().and_then(|c| c.id())
        };
        eprintln!("[live] pid after force_respawn: {pid_after:?}");
        assert_ne!(
            pid_before, pid_after,
            "force_respawn() must start a genuinely new process (pid must differ)"
        );

        bridge.shutdown_sync();
    }
}
