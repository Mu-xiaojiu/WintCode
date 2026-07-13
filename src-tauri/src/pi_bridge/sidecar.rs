//! Pi 子进程生命周期管理 + `PiBridge` 门面（对应 design 3.1 / 3.4 / 3.5）。
//!
//! 职责：
//!   - **lazy 启动**：首次 `send_chat_message` 才起 pi（避免开了 app 不聊天也常驻 node）。
//!   - **进程健康监控 + 退避重启**：reader 检测到 stdout EOF（进程退出）→ 标记死亡，
//!     下次 `ensure_started` 按指数退避（1→2→4→…上限 30s）重启，避免崩溃循环刷屏
//!     （`architecture-reliability.md` 2.1）。
//!   - **app 退出主动 kill**：`shutdown_sync()` 杀子进程，不留孤儿（reliability 2.1）。
//!     用**同步** child slot，使 `RunEvent::Exit` 回调里无需 async runtime 即可 kill。
//!   - **串行 prompt**：内部 `prompt_lock` 保证同一时刻只有一轮对话（Phase 1）。
//!
//! ## 凭据安全
//! `GLM_API_KEY` **只做存在性检查**（`env::var_os`），其值由父进程环境自动继承给 pi 子进程；
//! Rust 端从不读取 key 的值、不写配置、不打日志。对应 PRD AC「GLM_API_KEY 不落盘 / 不打日志」。

use crate::error::{AppError, Result};
use crate::pi_bridge::{protocol::RpcEvent, rpc_client};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, Mutex, OwnedMutexGuard};

/// 稳定运行超过该阈值后，重置 backoff 计数（一次稳定运行不该为未来偶发崩溃保留高退避）。
const UPTIME_BACKOFF_RESET: Duration = Duration::from_secs(30);
/// backoff 上限。
const BACKOFF_CAP_SECS: u64 = 30;

/// Pi sidecar 启动配置。
#[derive(Debug, Clone)]
pub struct SidecarConfig {
    /// GLM provider extension 的绝对路径（pi `--extension <abs>`）。
    pub extension_path: PathBuf,
    /// pi `--provider`（本期固定 `glm`）。
    pub provider: String,
    /// pi `--model`（默认 `glm-5.2`，可经 `GLM_MODEL` 覆盖）。
    pub model: String,
    /// 是否启用 pi 的 coding 工具集（bash/read/write/edit）。
    /// Phase 1 只要对话，默认 `false`（加 `--no-tools`）——当前 GLM 套壳网关处理不了带 tools
    /// 的请求（422）。将来"代码开发手臂"需要工具时置 `true`，且需换支持 tool-calling 的 provider。
    pub enable_tools: bool,
}

/// Pi 桥接门面：clone 友好（内部全 `Arc`）。
#[derive(Clone)]
pub struct PiBridge {
    inner: Arc<Inner>,
}

struct Inner {
    config: SidecarConfig,
    /// 当前 pi 进程的会话句柄；`None` = 未启动 / 已死亡待重启。
    /// async Mutex：send_prompt 在取事件时会跨 await 持有。
    session: Mutex<Option<Session>>,
    /// 当前 pi 子进程句柄（stdin/stdout 已 take），放在**同步** Mutex 里，
    /// 供 `shutdown_sync()` 在 `RunEvent::Exit` 回调里直接 `start_kill`，无需 async runtime。
    child_slot: Arc<StdMutex<Option<Child>>>,
    /// 序列化 prompt（Phase 1 单轮对话）。guard 跨整条流的生命周期。
    prompt_lock: Arc<Mutex<()>>,
    /// 触发优雅关闭。
    shutdown: Arc<AtomicBool>,
    /// 连续崩溃重启计数（供 backoff）。独立 Arc 以便 clone 进 reader task。
    restart_count: Arc<AtomicU32>,
}

struct Session {
    stdin: ChildStdin,
    /// reader task 的事件流。跨多轮 prompt 复用（pi 进程常驻）。
    rx: mpsc::Receiver<RpcEvent>,
    /// reader task 在 stdout EOF 后置 false；供 `ensure_started` 判断是否需重启。
    alive: Arc<AtomicBool>,
    /// reader task 句柄（保留以防意外取消）。
    _reader: tokio::task::JoinHandle<()>,
    started_at: Instant,
}

impl PiBridge {
    pub fn new(config: SidecarConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                session: Mutex::new(None),
                child_slot: Arc::new(StdMutex::new(None)),
                prompt_lock: Arc::new(Mutex::new(())),
                shutdown: Arc::new(AtomicBool::new(false)),
                restart_count: Arc::new(AtomicU32::new(0)),
            }),
        }
    }

    /// 确保 pi 已启动（lazy）。已启动且存活则直接返回；死亡则按 backoff 重启。
    pub async fn ensure_started(&self) -> Result<()> {
        let mut guard = self.inner.session.lock().await;

        if let Some(session) = guard.as_ref() {
            if session.alive.load(Ordering::SeqCst) {
                // 存活：若已稳定运行足够久，重置 backoff 计数。
                if session.started_at.elapsed() > UPTIME_BACKOFF_RESET {
                    self.inner.restart_count.store(0, Ordering::SeqCst);
                }
                return Ok(());
            }
            // 死亡：取出旧 session（reader 已结束，drop 无害）。旧 child 已退出，直接从 slot 丢弃。
            let dead = guard.take().expect("session was Some");
            tracing::warn!(uptime = ?dead.started_at.elapsed(), "pi sidecar session is dead, will restart");
            let _old_child = self.inner.child_slot.lock().unwrap().take();
        }

        // 按 backoff sleep（首启 count=0 不睡；之后 1→2→4→…）。
        self.backoff_sleep().await;

        // spawn 新进程。
        let (stdin, stdout, child) = spawn_pi(&self.inner.config)?;
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel::<RpcEvent>(64);

        let alive_for_reader = alive.clone();
        let restart_count = self.inner.restart_count.clone();
        let shutdown = self.inner.shutdown.clone();
        let reader = tokio::spawn(async move {
            rpc_client::run_reader(stdout, tx).await;
            // reader 结束 = stdout EOF = 进程已退出。
            alive_for_reader.store(false, Ordering::SeqCst);
            if !shutdown.load(Ordering::SeqCst) {
                let n = restart_count.fetch_add(1, Ordering::SeqCst) + 1;
                tracing::warn!(
                    restarts = n,
                    "pi sidecar exited; will back off before next restart"
                );
            } else {
                tracing::info!("pi sidecar exited during shutdown");
            }
        });

        // child 句柄放同步 slot（供 shutdown_sync kill）。
        *self.inner.child_slot.lock().unwrap() = Some(child);

        *guard = Some(Session {
            stdin,
            rx,
            alive,
            _reader: reader,
            started_at: Instant::now(),
        });
        tracing::info!(
            provider = %self.inner.config.provider,
            model = %self.inner.config.model,
            "pi sidecar started"
        );
        Ok(())
    }

    /// 发送一轮对话，返回一个事件流（`Delta` / `End` / `Error`，流结束即关闭）。
    ///
    /// 内部用 `prompt_lock` 序列化：返回的 receiver 被 drop 或流结束时才允许下一轮。
    pub async fn send_prompt(&self, message: &str) -> Result<mpsc::Receiver<RpcEvent>> {
        // 序列化 guard：跨整条流的生命周期（被 forwarder task 持有）。
        let prompt_guard = self.inner.prompt_lock.clone().lock_owned().await;
        self.ensure_started().await?;

        // 写 prompt（短暂持 session 锁）。
        {
            let mut g = self.inner.session.lock().await;
            let Some(session) = g.as_mut() else {
                return Err(AppError::Rpc("pi session not available".into()));
            };
            rpc_client::write_prompt(&mut session.stdin, message).await?;
        }

        // forwarder：把 session 内部 rx 的事件转发到调用方独占的 rx。
        let (out_tx, out_rx) = mpsc::channel::<RpcEvent>(64);
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _prompt_guard: OwnedMutexGuard<()> = prompt_guard;
            loop {
                // 仅在取一个事件时持 session 锁；事件间释放，让 ensure_started/重启有机会推进。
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
                            break; // 调用方不再读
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
                    None => {
                        // reader 结束 = 进程退出。下次 ensure_started 会按 backoff 重启。
                        tracing::warn!("pi event stream closed mid-prompt (process exited)");
                        let _ = out_tx
                            .send(RpcEvent::Error("pi process ended unexpectedly".into()))
                            .await;
                        break;
                    }
                }
            }
            // _prompt_guard drops here → 释放序列化
        });

        Ok(out_rx)
    }

    /// 优雅关闭（**同步**）：标记 shutdown 并 kill 子进程，不留孤儿（reliability 2.1）。
    ///
    /// 刻意同步——给 `RunEvent::Exit` 回调用，那里拿不到 async runtime。
    /// 进程退出时 OS 会回收子进程，无需 wait。
    pub fn shutdown_sync(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        let mut slot = self.inner.child_slot.lock().unwrap();
        if let Some(mut child) = slot.take() {
            match child.start_kill() {
                Ok(()) => tracing::info!("pi sidecar killed on shutdown"),
                Err(e) => tracing::warn!(error = %e, "failed to kill pi sidecar on shutdown"),
            }
        }
    }

    async fn backoff_sleep(&self) {
        let c = self.inner.restart_count.load(Ordering::SeqCst);
        if c == 0 {
            return;
        }
        // c=1 → 1s, c=2 → 2s, c=3 → 4s, ... 封顶 30s。
        let exp = (c - 1).min(5);
        let secs = (1u64 << exp).min(BACKOFF_CAP_SECS);
        tracing::warn!(restart_count = c, secs, "backing off before pi restart");
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
}

/// 组装并 spawn `npx pi --mode rpc` 子进程，返回 stdin/stdout/child 三件套。
///
/// **GLM_API_KEY 不进参数、不进 Rust 变量**：只做存在性检查；其值经父进程环境自动继承。
fn spawn_pi(config: &SidecarConfig) -> Result<(ChildStdin, ChildStdout, Child)> {
    if std::env::var_os("GLM_API_KEY").is_none() {
        // 只说"没设"，绝不暴露值。
        return Err(AppError::Spawn(
            "GLM_API_KEY environment variable not set (pi needs it to authenticate)".into(),
        ));
    }

    let mut cmd = build_command(config);
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        // stderr 继承到主进程控制台，便于诊断 pi 启动问题（不含 key）。
        .stderr(std::process::Stdio::inherit());

    tracing::info!(command = %describe_command(config), "spawning pi sidecar");

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Spawn(format!("failed to spawn pi: {e}")))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| AppError::Spawn("pi stdin not piped".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::Spawn("pi stdout not piped".into()))?;
    Ok((stdin, stdout, child))
}

/// 组装启动命令。Windows 上 npx 是 npx.cmd，必须经 `cmd /c` 才能找到
///（对应 spike 的 `shell: isWin`）。Rust spawn 不经 Node/libuv，spike 踩坑 #2 不影响我们。
fn build_command(config: &SidecarConfig) -> tokio::process::Command {
    #[cfg(windows)]
    {
        // tokio::process::Command 在 Windows 上提供 inherent 的 `creation_flags`。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = tokio::process::Command::new("cmd");
        cmd.arg("/c")
            .arg("npx")
            .arg("-y")
            .arg("@earendil-works/pi-coding-agent")
            .arg("--mode")
            .arg("rpc")
            .arg("--no-session")
            .arg("--extension")
            .arg(&config.extension_path)
            .arg("--provider")
            .arg(&config.provider)
            .arg("--model")
            .arg(&config.model);
        // Phase 1 只要对话、不发 coding 工具——这个套壳网关处理不了 pi 的带 tools 请求（422）。
        if !config.enable_tools {
            cmd.arg("--no-tools");
        }
        // 不弹额外控制台窗口。
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("npx");
        cmd.arg("-y")
            .arg("@earendil-works/pi-coding-agent")
            .arg("--mode")
            .arg("rpc")
            .arg("--no-session")
            .arg("--extension")
            .arg(&config.extension_path)
            .arg("--provider")
            .arg(&config.provider)
            .arg("--model")
            .arg(&config.model);
        if !config.enable_tools {
            cmd.arg("--no-tools");
        }
        cmd
    }
}

/// 给日志用的命令描述（**不含 key**——key 从不在参数里）。
fn describe_command(config: &SidecarConfig) -> String {
    format!(
        "npx @earendil-works/pi-coding-agent --mode rpc --extension {} --provider {} --model {}",
        config.extension_path.display(),
        config.provider,
        config.model
    )
}

// ───────────────────────── live 集成测试（需 GLM_API_KEY + 网络 + npx） ─────────────────────────
//
// 标 `#[ignore]`：`cargo test`（不带 --ignored）不跑、不触网。
// 手动跑：`GLM_API_KEY=... cargo test -- --ignored sidecar_live`

#[cfg(test)]
mod live_tests {
    use super::*;

    fn live_config() -> SidecarConfig {
        let ext = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("pi-extensions")
            .join("glm-provider.ts");
        let model = std::env::var("GLM_MODEL").unwrap_or_else(|_| "glm-5.2".into());
        SidecarConfig {
            extension_path: ext,
            provider: "glm".into(),
            model,
            enable_tools: false,
        }
    }

    /// 端到端：起真实 pi（GLM），发 prompt，断言至少收到一个 Delta + 一个 End。
    #[tokio::test]
    #[ignore]
    async fn sidecar_live_prompt_streams_delta_then_end() {
        if std::env::var_os("GLM_API_KEY").is_none() {
            eprintln!("[live] GLM_API_KEY not set, skipping even though --ignored passed");
            return;
        }
        // 诊断：初始化 tracing（reader/protocol 的 debug/warn 日志才可见）+ 回显关键 env 状态。
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("pi_bridge=debug,info"))
            .with_writer(std::io::stderr)
            .try_init();
        let cfg = live_config();
        eprintln!(
            "[live] GLM_API_KEY=SET  GLM_BASE_URL={}  GLM_MODEL={:?}",
            if std::env::var_os("GLM_BASE_URL").is_some() {
                "SET"
            } else {
                "NOT SET → extension 回退智谱官方端点（若你的 key 是第三方网关的，会鉴权失败）"
            },
            std::env::var("GLM_MODEL").ok(),
        );
        eprintln!(
            "[live] extension={} model={}",
            cfg.extension_path.display(),
            cfg.model
        );
        let bridge = PiBridge::new(cfg);
        let mut rx = bridge
            .send_prompt("用一个字回复：好")
            .await
            .expect("send_prompt should start pi and send");
        let mut got_delta = false;
        let mut got_end = false;
        while let Some(ev) = rx.recv().await {
            eprintln!("[live] event: {ev:?}");
            match ev {
                RpcEvent::Delta(t) => {
                    got_delta = true;
                    print!("{t}");
                }
                RpcEvent::End => {
                    got_end = true;
                    break;
                }
                RpcEvent::Error(m) => {
                    // 不立刻 panic：先打出来，让最终 assert 汇报 got_delta/got_end 状态。
                    eprintln!("[live] Error from pi: {m}");
                    break;
                }
            }
        }
        bridge.shutdown_sync();
        assert!(got_delta, "should have received at least one Delta");
        assert!(got_end, "should have received End (agent_end)");
    }
}
