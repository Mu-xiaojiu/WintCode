//! 屏幕感知模块（对应 architecture.md 4.2 感知引擎）。
//!
//! 组成：
//!   - `window_tracker`：Win32 拿活动窗口标题/进程/路径 + 场景判别（`classify_scene`）——阶段2a
//!   - `foreground_hook`：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 事件驱动监听前台切换——阶段2a
//!   - `trigger`：去抖/变化判定——阶段2a
//!   - 门面 `run_perception`：消费 hook 的 hwnd 流 → 去抖 → 隐私过滤 → publish `WindowFocused`——阶段2a
//!
//! **隐私（reliability 2.5）**：窗口标题/exe 路径敏感，只在内存，不进日志、不落盘；命中敏感黑名单
//! 时只发屏蔽标记给前端（title/exe 清空 redacted），不 publish 全量；`tracing` 只打 process_name
//! 或"window changed"，**绝不打 title/exe_path**（见 `run_perception` 注释 + grep 验证）。

pub mod change_detector;
pub mod foreground_hook;
pub mod screen_capture;
pub mod trigger;
pub mod window_tracker;

// re-export：change_detector / screen_capture 是内部子系统，供 mod.rs 门面统一暴露（design 4.2）。
pub use change_detector::{content_changed, hash, ImageHash, AHASH_THRESHOLD};
pub use screen_capture::{capture_window, encode_png_base64};

/// 可注入的「hwnd → 截图」获取器（design 二，仿 2a 的 `WindowInfoFn`）。
/// 默认（`None`）用 xcap `capture_window`；单测注入假 `RgbaImage`。
pub type CaptureFn = Box<dyn Fn(isize) -> Option<image::RgbaImage> + Send + 'static>;

// 事件总线层定义的类型，re-export 供 perception 复用，避免反向依赖（perception → event_bus）。
pub use window_tracker::{get_active_window, get_window_info, ActiveWindow};

use crate::event_bus::{Event, EventBus, ScreenPerceivedData, WindowFocusedData};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;

/// 敏感窗口黑名单关键字（小写子串匹配 title 或 exe_path，命中即屏蔽）。
///
/// 内置最小集（design 4.3）：密码管理器、银行/支付、隐私浏览。后续可配置化。
const SENSITIVE_KEYWORDS: &[&str] = &[
    // 密码管理器
    "keepass",
    "1password",
    "lastpass",
    "bitwarden",
    // 银行 / 支付
    "银行",
    "工行",
    "招行",
    "icbc",
    "cmb",
    "alipay",
    // 隐私浏览
    "incognito",
    "inprivate",
    "private",
];

/// 是否命中敏感黑名单（title 或 exe_path 任一含关键字，大小写不敏感）。
fn is_sensitive(win: &ActiveWindow) -> bool {
    let title_l = win.title.to_ascii_lowercase();
    let exe_l = win
        .exe_path
        .as_deref()
        .map(|p| p.to_ascii_lowercase())
        .unwrap_or_default();
    SENSITIVE_KEYWORDS
        .iter()
        .any(|k| title_l.contains(k) || exe_l.contains(k))
}

/// 把一个窗口作为 `WindowFocused` 广播到 bus。
///
/// **隐私**：命中黑名单时 `blocked=true` 且 `title` / `exe_path` **清空**（redacted）——
/// 既给前端"已屏蔽"信号，又避免把敏感标题泄露给未来订阅 bus 的模块（design 4.3 偏离）。
/// `process_name` / `scene` 保留（app 身份 + 类别，UI 在 blocked 时自行隐藏 process_name）。
fn publish_window(bus: &EventBus, win: &ActiveWindow) {
    if is_sensitive(win) {
        bus.publish(Event::WindowFocused(WindowFocusedData {
            process_name: win.process_name.clone(),
            title: String::new(),
            exe_path: None,
            pid: win.pid,
            scene: win.scene,
            blocked: true,
        }));
    } else {
        bus.publish(Event::WindowFocused(WindowFocusedData {
            process_name: win.process_name.clone(),
            title: win.title.clone(),
            exe_path: win.exe_path.clone(),
            pid: win.pid,
            scene: win.scene,
            blocked: false,
        }));
    }
}

/// 可注入的「hwnd(raw isize) → 窗口信息」获取器。
///
/// 默认（`None`）用 Win32 `get_window_info`；单测注入假数据以隔离 Win32、可复现。
pub type WindowInfoFn = Box<dyn Fn(isize) -> Option<ActiveWindow> + Send + 'static>;

/// 默认 fetcher：把 raw isize 转回 HWND，调真实 `get_window_info`。
#[cfg(windows)]
fn default_window_info(raw: isize) -> Option<ActiveWindow> {
    use windows::Win32::Foundation::HWND;
    // SAFETY: raw 来自 hook 回调或前台窗口的 hwnd 转换（foreground_hook::start 发的是 isize）；
    // get_window_info 内部会判空，过期 hwnd 取不到信息时返回 None。
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    get_window_info(hwnd)
}

#[cfg(not(windows))]
fn default_window_info(_raw: isize) -> Option<ActiveWindow> {
    None
}

/// 默认截图 fetcher：直接调 `screen_capture::capture_window`（xcap，跨平台，见 design 4.7）。
fn default_capture(hwnd: isize) -> Option<image::RgbaImage> {
    capture_window(hwnd)
}

/// 感知任务主体（async，不内部 spawn——由调用方 `tokio::spawn` / `tauri::async_runtime::spawn`）。
///
/// 数据流（对应 design 第三节）：
///   1. 启动先播种 `seed`（hook 不报启动时已存在的前台窗口；由调用方在装配点
///      `get_active_window()` 取好传入，`None` = 不播种）；
///   2. 消费 `hook_rx` 的 raw hwnd → 经 `window_info_fetcher`（默认 Win32）取窗口信息；
///      取不到（窗口已失效）→ 跳过；
///   3. `trigger::changed`？不变 → 跳过（去抖，避免刷屏）；
///   4. `paused`？暂停 → 跳过整个检测（连 fetch 都不做，真正"停止感知"）；
///   5. 命中敏感黑名单 → publish `WindowFocused{blocked:true, title:"", exe_path:None, ...}`，
///      **不截图**（阶段2b：比 2a 只 redact title 更严——根本不产生画面）；
///      否则 publish 正常 `WindowFocused` → 截图 → aHash 变化检测 → 变了才 publish `ScreenPerceived`。
///
/// **隐私**：`tracing` 只打 process_name / scene / "window changed" / "screen captured"，
/// **绝不打 title/exe_path/image_base64**。
///
/// 可注入参数（单测用）：
///   - `window_info_fetcher`：默认 `None`（用 Win32 `get_window_info`）；测试传 `Some(闭包)` 注假数据；
///   - `seed`：调用方装配时传 `get_active_window()` 的结果；测试传 `None`（不播种）或
///     `Some(win)`（控制种子）。把 `get_active_window()` 放到调用方，让单测完全确定（不在测试机
///     上调真实 Win32 拿非确定性前台窗口）。
///   - `capture_fetcher`（阶段2b新）：默认 `None`（用 xcap `capture_window`）；测试传 `Some(闭包)`
///     注假 `RgbaImage`，隔离真实截图。
pub async fn run_perception(
    bus: EventBus,
    mut hook_rx: mpsc::Receiver<isize>,
    paused: Arc<AtomicBool>,
    window_info_fetcher: Option<WindowInfoFn>,
    seed: Option<ActiveWindow>,
    capture_fetcher: Option<CaptureFn>,
) {
    let fetch: WindowInfoFn = window_info_fetcher.unwrap_or_else(|| Box::new(default_window_info));
    let capture: CaptureFn = capture_fetcher.unwrap_or_else(|| Box::new(default_capture));
    let mut last: Option<ActiveWindow> = None;
    let mut last_hash: Option<ImageHash> = None;

    // 1. 播种初始前台（hook 不报启动时已存在的前台窗口）。
    //    注意：种子分支不截图（design 未要求；2a 既有行为保持不变，截图触发仍从 hook 流开始）。
    if let Some(win) = seed {
        tracing::info!(process_name = %win.process_name, scene = ?win.scene, "perception: initial foreground");
        if !paused.load(Ordering::SeqCst) {
            publish_window(&bus, &win);
        }
        last = Some(win);
    }

    // 2. 消费 hook 的 hwnd 流。
    while let Some(raw) = hook_rx.recv().await {
        // 暂停 → 停止感知（不做 fetch、不截图、不发事件、不更新 last）。
        if paused.load(Ordering::SeqCst) {
            continue;
        }
        let Some(win) = fetch(raw) else {
            continue;
        };
        if !trigger::changed(&win, last.as_ref()) {
            continue;
        }
        // 变化了：更新 last（始终反映现实），再决定是否 publish。
        // 注意：这里只打 process_name，绝不打 title/exe_path。
        tracing::debug!(process_name = %win.process_name, scene = ?win.scene, "perception: window changed");
        last = Some(win.clone());

        if is_sensitive(&win) {
            // 黑名单命中：只发屏蔽标记，连截图都不做（比 2a 只 redact title 更严）。
            publish_window(&bus, &win);
            continue;
        }
        publish_window(&bus, &win);

        // 3. 截图 + aHash 变化检测（阶段2b新）。
        let Some(rgba) = capture(raw) else {
            // 窗口失效/最小化/xcap 失败：跳过本轮截图，不影响 WindowFocused 已发。
            tracing::debug!(process_name = %win.process_name, "perception: screen capture skipped (unavailable)");
            continue;
        };
        let new_hash = hash(&rgba);
        if !content_changed(new_hash, last_hash, AHASH_THRESHOLD) {
            // 画面内容未变（如仅标题文字微变）：省 encoding/算力，不发 ScreenPerceived，不更新 last_hash。
            continue;
        }
        let image_base64 = encode_png_base64(&rgba);
        let (width, height) = (rgba.width(), rgba.height());
        tracing::debug!(process_name = %win.process_name, scene = ?win.scene, "perception: screen captured");
        bus.publish(Event::ScreenPerceived(ScreenPerceivedData {
            image_base64,
            width,
            height,
            process_name: win.process_name.clone(),
            scene: win.scene,
            pid: win.pid,
        }));
        last_hash = Some(new_hash);
    }
    tracing::info!("perception task exiting (hook_rx closed)");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_bus::Scene;

    fn win(name: &str, title: &str, exe: Option<&str>) -> ActiveWindow {
        ActiveWindow {
            process_name: name.to_string(),
            title: title.to_string(),
            exe_path: exe.map(|s| s.to_string()),
            pid: 1,
            scene: Scene::Unknown,
        }
    }

    /// 构造一个永远返回固定假窗口的 fetcher（忽略 raw hwnd）。
    fn fake_fetcher(w: ActiveWindow) -> WindowInfoFn {
        Box::new(move |_raw| Some(w.clone()))
    }

    /// 构造一个固定返回某张假图的 capture fetcher（忽略 raw hwnd）。
    fn fake_capture(img: image::RgbaImage) -> CaptureFn {
        Box::new(move |_raw| Some(img.clone()))
    }

    /// 构造一个永远返回 `None` 的 capture fetcher（模拟窗口失效/xcap 失败）。
    fn no_capture() -> CaptureFn {
        Box::new(|_raw| None)
    }

    /// 棋盘格测试图（同 change_detector 单测手法，保证 aHash 能测出真实差异）。
    fn checkerboard(light: u8, dark: u8) -> image::RgbaImage {
        image::RgbaImage::from_fn(64, 64, |x, y| {
            let on = ((x / 8) + (y / 8)) % 2 == 0;
            let v = if on { light } else { dark };
            image::Rgba([v, v, v, 255])
        })
    }

    /// 跑一次 run_perception：发送若干 raw，drop tx 关闭，await 任务结束。
    /// 返回它发出的所有 `(WindowFocused, ScreenPerceived)` 事件。
    async fn run_case(
        initial: Option<ActiveWindow>,
        paused: bool,
        fetcher: Option<WindowInfoFn>,
        raws: Vec<isize>,
    ) -> (Vec<WindowFocusedData>, Vec<ScreenPerceivedData>) {
        run_case_with_capture(initial, paused, fetcher, raws, None).await
    }

    /// 同 `run_case`，额外可注入 `capture_fetcher`（2b 新；`None` 时不截图——`no_capture`）。
    async fn run_case_with_capture(
        initial: Option<ActiveWindow>,
        paused: bool,
        fetcher: Option<WindowInfoFn>,
        raws: Vec<isize>,
        capture_fetcher: Option<CaptureFn>,
    ) -> (Vec<WindowFocusedData>, Vec<ScreenPerceivedData>) {
        let bus = EventBus::new();
        let mut sub = bus.subscribe();
        let (tx, rx) = mpsc::channel::<isize>(64);
        let paused_flag = Arc::new(AtomicBool::new(paused));
        let capture = capture_fetcher.or_else(|| Some(no_capture()));

        let handle = tokio::spawn(run_perception(
            bus.clone(),
            rx,
            paused_flag,
            fetcher,
            initial,
            capture,
        ));

        for r in raws {
            let _ = tx.send(r).await;
        }
        // 让任务有机会处理：yield 一下。
        tokio::task::yield_now().await;
        drop(tx);
        handle.await.unwrap();

        let mut windows = Vec::new();
        let mut screens = Vec::new();
        loop {
            match sub.try_recv() {
                Ok(Event::WindowFocused(d)) => windows.push(d),
                Ok(Event::ScreenPerceived(d)) => screens.push(d),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        (windows, screens)
    }

    #[tokio::test]
    async fn seed_publishes_once() {
        // 种子存在 + 未暂停 → 发一条。
        let (events, _) = run_case(Some(win("Code", "main.rs", None)), false, None, vec![]).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].process_name, "Code");
        assert!(!events[0].blocked);
    }

    #[tokio::test]
    async fn unchanged_window_not_published() {
        // 种子 = Code/a；hook 再发同样的 → changed=false → 不发。
        let seed = win("Code", "main.rs", None);
        let fetch = fake_fetcher(win("Code", "main.rs", None));
        let (events, _) = run_case(Some(seed), false, Some(fetch), vec![1]).await;
        // 只有种子那一条。
        assert_eq!(events.len(), 1);
    }

    #[tokio::test]
    async fn changed_window_published() {
        // 种子 = Code/a；hook 发 Chrome/b → 变化 → 发。
        let fetch = fake_fetcher(win("Chrome", "google", None));
        let (events, _) =
            run_case(Some(win("Code", "main.rs", None)), false, Some(fetch), vec![1]).await;
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].process_name, "Chrome");
    }

    #[tokio::test]
    async fn paused_publishes_nothing() {
        // 暂停 → 种子也不发、hook 事件也不发。
        let fetch = fake_fetcher(win("Chrome", "google", None));
        let (events, screens) =
            run_case(Some(win("Code", "main.rs", None)), true, Some(fetch), vec![1, 2]).await;
        assert!(events.is_empty(), "paused should publish nothing, got {events:?}");
        assert!(screens.is_empty(), "paused should not capture screen either");
    }

    #[tokio::test]
    async fn blacklist_publishes_blocked_and_redacted() {
        // 命中 keepass（title 含 "KeePass"）→ blocked=true，title/exe 清空。
        let sensitive = win("KeePass", "KeePass - MyVault", Some("C:\\app\\KeePass.exe"));
        let fetch = fake_fetcher(sensitive.clone());
        let (events, _) = run_case(None, false, Some(fetch), vec![1]).await;
        assert_eq!(events.len(), 1);
        assert!(events[0].blocked, "should be blocked");
        assert_eq!(events[0].title, "", "title should be redacted");
        assert!(events[0].exe_path.is_none(), "exe_path should be redacted");
    }

    #[tokio::test]
    async fn blacklist_by_exe_path() {
        // exe_path 含 "1password"（title 不含）→ 仍命中。
        let sensitive = win(
            "1Password",
            "Chrome",
            Some("/usr/local/app/1password/1password-helper"),
        );
        let fetch = fake_fetcher(sensitive);
        let (events, _) = run_case(None, false, Some(fetch), vec![1]).await;
        assert_eq!(events.len(), 1);
        assert!(events[0].blocked);
        assert!(events[0].exe_path.is_none());
    }

    #[tokio::test]
    async fn blacklist_chinese_keyword() {
        // title 含"银行"（中文，不需 lowercasing）→ 命中。
        let sensitive = win("BankApp", "某银行 网银", None);
        let fetch = fake_fetcher(sensitive);
        let (events, _) = run_case(None, false, Some(fetch), vec![1]).await;
        assert_eq!(events.len(), 1);
        assert!(events[0].blocked);
    }

    #[tokio::test]
    async fn normal_window_not_blocked() {
        // 普通窗口 → blocked=false，title/exe 保留（bus 是内部可信通道）。
        let normal = win("Code", "main.rs", Some("/usr/bin/code"));
        let fetch = fake_fetcher(normal.clone());
        let (events, _) = run_case(None, false, Some(fetch), vec![1]).await;
        assert_eq!(events.len(), 1);
        assert!(!events[0].blocked);
        assert_eq!(events[0].title, "main.rs");
        assert_eq!(events[0].exe_path.as_deref(), Some("/usr/bin/code"));
    }

    #[test]
    fn is_sensitive_unit() {
        assert!(is_sensitive(&win("x", "KeePass", None)));
        assert!(is_sensitive(&win("x", "normal", Some("/a/1password/b"))));
        assert!(is_sensitive(&win("x", "Incognito tab", None)));
        assert!(is_sensitive(&win("x", "招商银行", None)));
        assert!(!is_sensitive(&win("Code", "main.rs", Some("/usr/bin/code"))));
        assert!(!is_sensitive(&win("Explorer", "桌面", None)));
    }

    // ---- 阶段2b：截图 + aHash 整合（D6） ----

    #[tokio::test]
    async fn screen_changed_publishes_screen_perceived() {
        // 窗口变化 + 假截图 Some + aHash 首次（prev=None）必变 → 发 ScreenPerceived。
        let fetch = fake_fetcher(win("Chrome", "google", None));
        let capture = fake_capture(checkerboard(200, 50));
        let (windows, screens) = run_case_with_capture(
            Some(win("Code", "main.rs", None)),
            false,
            Some(fetch),
            vec![1],
            Some(capture),
        )
        .await;
        assert_eq!(windows.len(), 2, "window focus events unaffected");
        assert_eq!(screens.len(), 1, "should publish ScreenPerceived once");
        assert!(!screens[0].image_base64.is_empty());
        assert_eq!(screens[0].process_name, "Chrome");
    }

    #[tokio::test]
    async fn identical_screenshots_publish_screen_perceived_once() {
        // 连续两次窗口切换但截图内容相同（aHash 未变）→ 第二次不发 ScreenPerceived，
        // WindowFocused 仍随每次窗口变化各发一条。
        let fetch1 = win("Chrome", "tab-a", None);
        let fetch2 = win("Chrome", "tab-b", None); // title 变了 → trigger::changed 判定变化
        let same_shot = checkerboard(200, 50);
        let img_for_closure = same_shot.clone();
        let calls = std::sync::atomic::AtomicU32::new(0);
        let seq_fetcher: WindowInfoFn = {
            let f1 = fetch1.clone();
            let f2 = fetch2.clone();
            Box::new(move |_raw| {
                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Some(if n == 1 { f1.clone() } else { f2.clone() })
            })
        };
        let capture = fake_capture(img_for_closure);
        let (windows, screens) = run_case_with_capture(
            Some(win("Code", "main.rs", None)),
            false,
            Some(seq_fetcher),
            vec![1, 2],
            Some(capture),
        )
        .await;
        assert_eq!(windows.len(), 3, "3 distinct window states (seed + 2 changes)");
        assert_eq!(
            screens.len(),
            1,
            "identical screenshot content should only publish ScreenPerceived once"
        );
    }

    #[tokio::test]
    async fn capture_none_skips_screen_perceived_without_panic() {
        // capture 返回 None（窗口失效/xcap 失败）→ 不发 ScreenPerceived、不崩。
        let fetch = fake_fetcher(win("Chrome", "google", None));
        let (windows, screens) = run_case_with_capture(
            Some(win("Code", "main.rs", None)),
            false,
            Some(fetch),
            vec![1],
            Some(no_capture()),
        )
        .await;
        assert_eq!(windows.len(), 2);
        assert!(screens.is_empty());
    }

    #[tokio::test]
    async fn blacklist_window_skips_capture() {
        // 黑名单窗口：不截图（capture_fetcher 不被调）+ 不发 ScreenPerceived。
        use std::sync::atomic::AtomicU32;
        let sensitive = win("KeePass", "KeePass - MyVault", Some("C:\\app\\KeePass.exe"));
        let fetch = fake_fetcher(sensitive);
        let call_count = Arc::new(AtomicU32::new(0));
        let counted_capture: CaptureFn = {
            let count = call_count.clone();
            let img = checkerboard(200, 50);
            Box::new(move |_raw| {
                count.fetch_add(1, Ordering::SeqCst);
                Some(img.clone())
            })
        };
        let (windows, screens) =
            run_case_with_capture(None, false, Some(fetch), vec![1], Some(counted_capture)).await;
        assert_eq!(windows.len(), 1);
        assert!(windows[0].blocked);
        assert!(screens.is_empty(), "blacklisted window must not publish ScreenPerceived");
        assert_eq!(
            call_count.load(Ordering::SeqCst),
            0,
            "capture_fetcher must not be called for blacklisted window"
        );
    }

    #[tokio::test]
    async fn paused_skips_capture_entirely() {
        // 暂停：不截图（capture_fetcher 不被调）。
        use std::sync::atomic::AtomicU32;
        let fetch = fake_fetcher(win("Chrome", "google", None));
        let call_count = Arc::new(AtomicU32::new(0));
        let counted_capture: CaptureFn = {
            let count = call_count.clone();
            let img = checkerboard(200, 50);
            Box::new(move |_raw| {
                count.fetch_add(1, Ordering::SeqCst);
                Some(img.clone())
            })
        };
        let (windows, screens) = run_case_with_capture(
            Some(win("Code", "main.rs", None)),
            true,
            Some(fetch),
            vec![1],
            Some(counted_capture),
        )
        .await;
        assert!(windows.is_empty());
        assert!(screens.is_empty());
        assert_eq!(call_count.load(Ordering::SeqCst), 0);
    }
}
