//! 去抖/变化判定（对应 design 4.2）。
//!
//! hook 可能重复触发同一窗口（或前台没真正切换），`changed` 比较窗口身份（process_name + title），
//! 相同则不算变化——上层据此跳过，避免刷屏。

use super::ActiveWindow;

/// `a` 与 `b` 是否代表不同的窗口（process_name + title 任一不同即变）。
/// `b == None`（首次/尚无记录）时恒为"已变化"。
pub fn changed(a: &ActiveWindow, b: Option<&ActiveWindow>) -> bool {
    match b {
        None => true,
        Some(prev) => a.process_name != prev.process_name || a.title != prev.title,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_bus::Scene;

    fn win(name: &str, title: &str) -> ActiveWindow {
        ActiveWindow {
            process_name: name.to_string(),
            title: title.to_string(),
            exe_path: None,
            pid: 1,
            scene: Scene::Unknown,
        }
    }

    #[test]
    fn first_is_changed() {
        assert!(changed(&win("Code", "a"), None));
    }

    #[test]
    fn same_window_not_changed() {
        let w = win("Code", "a");
        assert!(!changed(&w, Some(&w)));
        assert!(!changed(&win("Code", "a"), Some(&win("Code", "a"))));
    }

    #[test]
    fn different_title_is_changed() {
        assert!(changed(&win("Code", "a"), Some(&win("Code", "b"))));
    }

    #[test]
    fn different_process_is_changed() {
        assert!(changed(&win("Code", "a"), Some(&win("Chrome", "a"))));
    }
}
