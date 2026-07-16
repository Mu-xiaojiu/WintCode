//! 活动窗口检测（对应 architecture.md 4.2 window_tracker + spike-active-window）。
//!
//! 源自已验证的 spike（`examples/spike_active_window.rs`，迁入后已删除）：
//! 用 `windows` crate 调 Win32 拿前台窗口的标题 / pid / exe 路径，再派生 process_name（exe stem）
//! 与场景（`classify_scene`）。
//!
//! **隐私（reliability 2.5）**：`ActiveWindow.title` / `exe_path` 敏感，**绝不进日志、不落盘**——
//! 本模块内部只用它们做场景判别和黑名单匹配，不打 `tracing`。

use crate::event_bus::Scene;
use serde::Serialize;

#[cfg(windows)]
use windows::core::PWSTR;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HWND};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowTextLengthW, GetWindowThreadProcessId,
};

/// 检测到的活动窗口。
///
/// `title` / `exe_path` 敏感——只在内存，不进日志、不落盘（见模块文档）。
#[derive(Debug, Clone, Serialize)]
pub struct ActiveWindow {
    pub process_name: String,
    pub title: String,
    pub exe_path: Option<String>,
    pub pid: u32,
    #[serde(skip)]
    pub scene: Scene,
}

/// 内置进程名 → 场景表（小写匹配，architecture 4.2 window_tracker 职责）。
/// 后续可配置化（design 4.3）。
fn classify_scene(process_name: &str) -> Scene {
    let p = process_name.to_ascii_lowercase();
    // 去掉常见后缀（".exe"）后再比，但匹配也容忍带后缀。
    let stem = p.strip_suffix(".exe").unwrap_or(&p);
    let eq = |target: &str| stem == target;
    let contains = |targets: &[&str]| targets.iter().any(|t| stem.contains(t));

    if contains(&["code", "cursor", "idea", "pycharm", "webstorm", "goland", "rustrover"])
        || eq("devenv")
    {
        Scene::Coding
    } else if contains(&["chrome", "msedge", "firefox", "brave", "opera", "vivaldi"]) {
        Scene::Browsing
    } else if contains(&[
        "acrobat",
        "sumatrapdf",
        "winword",
        "excel",
        "powerpnt",
        "onenote",
        "wps",
        "foxit",
    ]) {
        Scene::Reading
    } else if contains(&[
        "windowsterminal",
        "powershell",
        "cmd",
        "wezterm",
        "alacritty",
        "conhost",
        "wt",
    ]) {
        Scene::Terminal
    } else if eq("explorer") {
        Scene::FileExplorer
    } else if contains(&[
        "wxwork",
        "dingtalk",
        "wechat",
        "qq",
        "telegram",
        "slack",
        "teams",
        "discord",
        "feishu",
        "lark",
    ]) {
        Scene::Communication
    } else {
        Scene::Unknown
    }
}

#[cfg(windows)]
fn process_name_from_path(exe_path: &str) -> String {
    std::path::Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| exe_path.to_string())
}

/// 拿当前前台窗口信息（best-effort，拿不到返回 None）。
///
/// Windows 实现；非 Windows 返回 None（design 4.5：跨平台编译，功能只在 Windows 生效）。
#[cfg(windows)]
pub fn get_active_window() -> Option<ActiveWindow> {
    // SAFETY: GetForegroundWindow 无参数，返回当前前台窗口句柄；只读，无副作用。
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    get_window_info(hwnd)
}

#[cfg(not(windows))]
pub fn get_active_window() -> Option<ActiveWindow> {
    None
}

/// 按 hwnd 拿窗口信息（供 hook 回调拿到的 hwnd 复用同一套提取逻辑）。
#[cfg(windows)]
pub fn get_window_info(hwnd: HWND) -> Option<ActiveWindow> {
    // SAFETY: 下列 Win32 调用只读窗口/进程信息；hwnd 由调用方保证有效（hook 回调或前台窗口）。
    unsafe {
        if hwnd.0.is_null() {
            return None;
        }

        // 标题（敏感——只在内存，不进日志）
        let len = GetWindowTextLengthW(hwnd);
        let mut title_buf = vec![0u16; (len.max(0) as usize) + 1];
        let written = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..(written.max(0) as usize)]);

        // pid
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));

        // exe 路径（best-effort，拿不到返回 None，不影响主流程）
        let exe_path = if pid > 0 {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                .ok()
                .and_then(|h| {
                    let mut path = [0u16; 1024];
                    let mut size = path.len() as u32;
                    let ok = QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_FORMAT(0),
                        PWSTR(path.as_mut_ptr()),
                        &mut size as *mut u32,
                    )
                    .is_ok();
                    let _ = CloseHandle(h);
                    ok.then(|| String::from_utf16_lossy(&path[..size as usize]))
                })
        } else {
            None
        };

        let process_name = exe_path
            .as_deref()
            .map(process_name_from_path)
            .unwrap_or_default();
        let scene = classify_scene(&process_name);

        Some(ActiveWindow {
            process_name,
            title,
            exe_path,
            pid,
            scene,
        })
    }
}

#[cfg(not(windows))]
pub fn get_window_info(_hwnd: ()) -> Option<ActiveWindow> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_coding() {
        assert_eq!(classify_scene("Code"), Scene::Coding);
        assert_eq!(classify_scene("code.exe"), Scene::Coding);
        assert_eq!(classify_scene("Cursor"), Scene::Coding);
    }

    #[test]
    fn classify_browsing() {
        assert_eq!(classify_scene("chrome"), Scene::Browsing);
        assert_eq!(classify_scene("msedge"), Scene::Browsing);
        assert_eq!(classify_scene("firefox"), Scene::Browsing);
    }

    #[test]
    fn classify_reading() {
        assert_eq!(classify_scene("Acrobat"), Scene::Reading);
        assert_eq!(classify_scene("WINWORD"), Scene::Reading);
        assert_eq!(classify_scene("SumatraPDF"), Scene::Reading);
    }

    #[test]
    fn classify_terminal() {
        assert_eq!(classify_scene("WindowsTerminal"), Scene::Terminal);
        assert_eq!(classify_scene("powershell"), Scene::Terminal);
        assert_eq!(classify_scene("wezterm-gui"), Scene::Terminal);
    }

    #[test]
    fn classify_file_explorer_and_communication() {
        assert_eq!(classify_scene("explorer"), Scene::FileExplorer);
        assert_eq!(classify_scene("WXWork"), Scene::Communication);
        assert_eq!(classify_scene("DingTalk"), Scene::Communication);
    }

    #[test]
    fn classify_unknown() {
        assert_eq!(classify_scene("something-weird"), Scene::Unknown);
        assert_eq!(classify_scene(""), Scene::Unknown);
    }

    #[test]
    fn process_name_strips_suffix() {
        #[cfg(windows)]
        assert_eq!(process_name_from_path("C:\\Program Files\\Code\\Code.exe"), "Code");
    }

    /// live 测试：手动跑 `cargo test -- --ignored get_active_window_live`，
    /// 断言前台有窗口时能拿到 Some。
    #[cfg(windows)]
    #[ignore]
    #[test]
    fn get_active_window_live() {
        let win = get_active_window().expect("expected a foreground window");
        eprintln!("[live] process_name = {}", win.process_name);
        eprintln!("[live] pid = {}", win.pid);
        assert!(win.pid > 0);
    }
}
