//! 屏幕截图（对应 design 4.1，代码迁自 `examples/spike_screenshot.rs`）。
//!
//! spike 已验证（`research/spike-screenshot.md`）：`xcap::Window.id()` == Win32 HWND，
//! 2a 的 `foreground_hook` 拿到的 hwnd 可直接匹配 xcap 窗口，无需维护第二套窗口标识。
//!
//! **隐私（reliability 2.5）**：`RgbaImage` 只在内存中流转，本模块不写文件/DB，
//! 调用方（`run_perception`）用完（算完 hash + 编码 base64 后）即弃，不留副本。

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use image::{ImageEncoder, RgbaImage};
use xcap::Window;

/// 截取 `hwnd` 对应窗口的图像。
///
/// - `Window::all()` 枚举全部窗口，按 `id() == hwnd` 匹配（xcap 无 `from_hwnd` API，
///   spike 已确认枚举匹配在窗口切换这种低频场景下开销可忽略）。
/// - 窗口已失效（关闭/最小化）、枚举失败、匹配不到、截图失败 → 统一 `None`（热路径不上抛，
///   调用方 log debug 后跳过本轮，见 `error-handling.md`）。
pub fn capture_window(hwnd: isize) -> Option<RgbaImage> {
    let windows = Window::all().ok()?;
    let target = windows.into_iter().find(|w| w.id().ok().map(|id| id as isize) == Some(hwnd))?;
    target.capture_image().ok()
}

/// 把 `RgbaImage` 编码成 PNG 再转 base64（标准视觉 API 输入格式，见 design 4.3）。
pub fn encode_png_base64(img: &RgbaImage) -> String {
    let mut bytes: Vec<u8> = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    // 编码失败极罕见（内存里的合法 RgbaImage 理论上总能编码成 PNG）；失败时返回空串，
    // 调用方按"截图失败"同等对待（不 publish 带 image 的事件）。
    let encoded = encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .is_ok();
    if !encoded {
        return String::new();
    }
    BASE64_STANDARD.encode(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_png_base64_produces_valid_png_header() {
        let img = RgbaImage::from_fn(4, 4, |_, _| image::Rgba([10, 20, 30, 255]));
        let b64 = encode_png_base64(&img);
        assert!(!b64.is_empty());
        let bytes = BASE64_STANDARD.decode(&b64).expect("valid base64");
        // PNG 文件签名：89 50 4E 47 0D 0A 1A 0A
        assert_eq!(&bytes[0..8], &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    }

    #[test]
    fn capture_window_unknown_hwnd_returns_none() {
        // 一个不太可能真实存在的 hwnd 值，验证"匹配不到 → None"而不是 panic。
        assert!(capture_window(isize::MAX).is_none());
    }

    /// live 测试：实际截取当前前台窗口（Windows only，需要真实桌面环境，CI/无头环境下跳过）。
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn live_capture_foreground_window() {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = unsafe { GetForegroundWindow() }.0 as isize;
        let img = capture_window(hwnd).expect("should capture foreground window");
        assert!(img.width() > 0 && img.height() > 0);
        let b64 = encode_png_base64(&img);
        assert!(!b64.is_empty());
    }
}
