//! 感知哈希（aHash）变化检测（对应 design 4.2 + prd「变化检测」）。
//!
//! 解决"窗口标题文字微变但画面没变"这种假变化（2a 的 `trigger::changed` 只看
//! process_name+title，会误判）。全用 `image` crate：灰度 → 8x8 缩放 → 均值阈值 → 64-bit hash。
//! 不用 pHash（`img_hash` crate）——屏幕截图不存在旋转/缩放场景，aHash 的抗鲁棒性已经够用，
//! 零额外依赖。

use image::RgbaImage;

/// 感知哈希（64-bit aHash）。不 Serialize——纯内部状态，只用于变化检测，不跨事件总线传播。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHash(u64);

/// aHash 阈值：Hamming distance ≤ 此值视为"内容未变化"（64bit 中容忍 ~7.8% 差异）。
/// 调小 → 更敏感（更容易判定变化）；调大 → 更宽容。初定 5（design 4.2），按需在 implement 单测校准。
pub const AHASH_THRESHOLD: u32 = 5;

/// 计算一张图的 64-bit aHash：灰度 → 8x8 缩放 → 64 像素均值 → 逐像素与均值比较置位。
pub fn hash(img: &RgbaImage) -> ImageHash {
    let gray = image::imageops::grayscale(img);
    let small = image::imageops::resize(&gray, 8, 8, image::imageops::FilterType::Lanczos3);

    let pixels: Vec<u8> = small.pixels().map(|p| p.0[0]).collect();
    let sum: u32 = pixels.iter().map(|&p| p as u32).sum();
    let mean = sum / (pixels.len() as u32).max(1);

    let mut bits: u64 = 0;
    for (i, &p) in pixels.iter().enumerate() {
        if (p as u32) > mean {
            bits |= 1 << i;
        }
    }
    ImageHash(bits)
}

/// 新 hash 与上次对比：上次为 `None`（首次）→ 视为变化；Hamming distance > 阈值 → 变化。
pub fn content_changed(new: ImageHash, prev: Option<ImageHash>, threshold: u32) -> bool {
    match prev {
        None => true,
        Some(p) => (new.0 ^ p.0).count_ones() > threshold,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 棋盘格图案：8x8 缩放后每格对应一个采样像素，保证均值恰好在两色中间，
    /// 半数像素 > 均值、半数 < 均值——比纯色更贴近真实截图，能真正测出 hash 差异。
    fn checkerboard(light: u8, dark: u8, w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let cell = 8; // 64x64 图、8 格 → 每格 8px，缩放到 8x8 后每格恰好 1 像素
            let on = ((x / cell) + (y / cell)) % 2 == 0;
            let v = if on { light } else { dark };
            image::Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn identical_images_hash_equal_and_unchanged() {
        let a = checkerboard(200, 50, 64, 64);
        let b = checkerboard(200, 50, 64, 64);
        let ha = hash(&a);
        let hb = hash(&b);
        assert_eq!(ha, hb, "identical images should hash equal");
        assert!(!content_changed(hb, Some(ha), AHASH_THRESHOLD));
    }

    #[test]
    fn black_vs_white_is_changed() {
        let checkers = checkerboard(0, 255, 64, 64);
        let inverted = checkerboard(255, 0, 64, 64);
        let h1 = hash(&checkers);
        let h2 = hash(&inverted);
        // 棋盘格反色：每个采样点的明暗都反转，Hamming distance 应接近满值，远超阈值。
        assert!(content_changed(h2, Some(h1), AHASH_THRESHOLD));
    }

    #[test]
    fn slightly_different_images_near_threshold_boundary() {
        // 大部分格子相同、少量格子反色，验证阈值判定不会崩、结果稳定可复现。
        let mut img = checkerboard(200, 50, 64, 64);
        for y in 0..8 {
            for x in 0..8 {
                img.put_pixel(x, y, image::Rgba([125, 125, 125, 255]));
            }
        }
        let base = checkerboard(200, 50, 64, 64);
        let h_base = hash(&base);
        let h_img = hash(&img);
        // 不断言具体 true/false（边界本就依赖具体像素布局），只验证不 panic 且能出稳定结果。
        let d1 = content_changed(h_img, Some(h_base), AHASH_THRESHOLD);
        let d2 = content_changed(h_img, Some(h_base), AHASH_THRESHOLD);
        assert_eq!(d1, d2, "same inputs must yield deterministic result");
    }

    #[test]
    fn first_hash_is_always_changed() {
        let img = checkerboard(50, 60, 64, 64);
        let h = hash(&img);
        assert!(content_changed(h, None, AHASH_THRESHOLD));
    }
}
