//! 前台窗口切换监听（事件驱动，对应 design 4.1 + spike-foreground-hook）。
//!
//! 源自已验证的 spike（`examples/spike_foreground_hook.rs`，迁入后已删除）：
//! 用 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)` + 专用线程的
//! `PeekMessageW` 循环——前台窗口一切换 OS 主动通知，闲时零开销、无轮询延迟。
//!
//! ## 线程模型（一次做对）
//! - **专用 OS 线程**：OUTOFCONTEXT 事件经"安装 hook 的线程"消息队列投递，该线程必须跑消息循环。
//!   用 `std::thread::spawn` 起专用线程装 hook + `PeekMessageW` 循环（spike 验证 PeekMessage 会
//!   派发 win 事件，无需 GetMessage 阻塞、无需 DispatchMessage）。
//! - **回调要快**：`WINEVENTPROC` 只 `try_send(hwnd)` 到 `tokio::sync::mpsc`（满了丢，可丢语义），
//!   不做重活；重活在 async 端（`spawn_perception`）做。
//! - **Send 桥接**：`HWND` 是裸指针（非 `Send`），不能直接进 mpsc。这里把 `HWND` 转成 `isize`
//!   跨 channel 传递（消费端再转回 `HWND`），isize 是 `Send`。
//! - **关闭**：`Arc<AtomicBool>` shutdown 标志 → hook 线程 PeekMessage 循环退出 → `UnhookWinEvent`
//!   → join，不留孤儿线程。
//!
//! ## 非 Windows
//! `start()` 返回一个已关闭的 receiver（sender 立即 drop）+ no-op handle，保证跨平台编译；
//! 功能只在 Windows 生效（design 4.5）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use tokio::sync::mpsc;

// 稳定 Win32 常量（windows crate v0.62 未导出符号，直接用值，见 spike-foreground-hook.md）。
#[cfg(windows)]
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
#[cfg(windows)]
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;

#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK, WINEVENTPROC};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE};

/// 启动前台窗口切换监听。
///
/// 返回 `(receiver, handle)`：receiver 收到的是新前台窗口的 hwnd（以 `isize` 表示，消费端转回）；
/// handle 用于干净关闭（`shutdown()`）。**hook 不报启动时已存在的前台窗口**——播种由调用方做。
pub fn start() -> (mpsc::Receiver<isize>, ForegroundHookHandle) {
    let (tx, rx) = mpsc::channel::<isize>(64);

    #[cfg(windows)]
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_thread = stop.clone();

        // tx move 进专用线程；线程内设置 thread_local（回调与循环同线程，thread_local 可见）。
        let join = thread::Builder::new()
            .name("foreground-hook".to_string())
            .spawn(move || unsafe {
                // 回调是 `extern "system" fn`（无捕获），通过 thread_local 拿到 Sender。
                // 在本线程设置——回调也在本线程被 OS 调用。
                CURRENT_SENDER.with(|cell| *cell.borrow_mut() = Some(tx));

                let cb: WINEVENTPROC = Some(on_foreground);
                // OUTOFCONTEXT：hmodwineventproc 传 Default::default()（NULL）。
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    Default::default(),
                    cb,
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if hook.is_invalid() {
                    tracing::warn!("SetWinEventHook 失败，前台窗口监听未生效");
                    return;
                }

                let mut msg = MSG::default();
                // OUTOFCONTEXT 事件经本线程消息队列投递，PeekMessage 抽队列时触发回调。
                while !stop_for_thread.load(Ordering::SeqCst) {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {}
                    thread::sleep(Duration::from_millis(20));
                }
                let _ = UnhookWinEvent(hook);
            })
            .expect("failed to spawn foreground-hook thread");

        (
            rx,
            ForegroundHookHandle {
                stop: Some(stop),
                join: Some(join),
            },
        )
    }

    #[cfg(not(windows))]
    {
        // 非 Windows：tx 立即 drop → receiver 收到 None（关闭），消费端 loop 退出。
        drop(tx);
        (rx, ForegroundHookHandle { stop: None, join: None })
    }
}

#[cfg(windows)]
thread_local! {
    /// 回调（`extern "system" fn`，无捕获）通过 thread_local 拿到当前线程的 Sender。
    /// 仅在 hook 专用线程上设置/读，单线程安全。
    static CURRENT_SENDER: std::cell::RefCell<Option<mpsc::Sender<isize>>> =
        const { std::cell::RefCell::new(None) };
}

/// WinEventProc 回调（前台窗口切换时 OS 在 hook 线程上调用）。
///
/// 只 `try_send` hwnd 到 mpsc（满了丢，可丢语义），不做重活。
#[cfg(windows)]
unsafe extern "system" fn on_foreground(
    _h: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // 只关心窗口本身（OBJID_WINDOW=0），忽略子对象；hwnd 空也跳过。
    if id_object != 0 || hwnd.0.is_null() {
        return;
    }
    let raw = hwnd.0 as isize;
    CURRENT_SENDER.with(|cell| {
        if let Some(tx) = cell.borrow().as_ref() {
            // try_send 非阻塞；满了直接丢（可丢语义）。
            let _ = tx.try_send(raw);
        }
    });
}

/// hook 线程的关闭句柄。drop 或显式 `shutdown()` 会置位 shutdown 标志 → 线程退出循环 →
/// UnhookWinEvent → join，不留孤儿。
pub struct ForegroundHookHandle {
    stop: Option<Arc<AtomicBool>>,
    join: Option<thread::JoinHandle<()>>,
}

impl ForegroundHookHandle {
    /// 关闭 hook：置位标志 → 等线程退出（线程内 UnhookWinEvent）。
    pub fn shutdown(&mut self) {
        if let (Some(stop), Some(join)) = (self.stop.take(), self.join.take()) {
            stop.store(true, Ordering::SeqCst);
            if join.join().is_err() {
                tracing::warn!("foreground-hook 线程 join 失败");
            }
        }
    }
}

impl Drop for ForegroundHookHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// live smoke：装 hook、sleep 一会儿、干净卸载不崩。
    /// 手动跑：`cargo test -- --ignored foreground_hook_smoke`（跑起来后 Alt-Tab 切换几次窗口）。
    #[ignore]
    #[tokio::test]
    async fn foreground_hook_smoke() {
        let (mut rx, mut handle) = start();
        // 给点时间装 hook + 手动切窗口。
        tokio::time::sleep(Duration::from_secs(5)).await;
        // 尝试收一个 hwnd（没切窗口也可能有，不强断言数量，只验证不崩 + 干净退出）。
        let _ = rx.try_recv();
        handle.shutdown();
        // shutdown 后 receiver 应能感知关闭（sender 在线程退出后 drop）。
        // 不强断言 None（时序），重点是没 panic、无孤儿。
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn non_windows_returns_closed_receiver() {
        let (mut rx, mut handle) = start();
        // 非 Windows：sender 已 drop → recv 返回 None。
        assert!(rx.recv().await.is_none());
        handle.shutdown(); // no-op，不应 panic
    }
}
