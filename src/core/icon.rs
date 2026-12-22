//! 从 Windows Shell 提取程序、快捷方式、文件夹或文件的真实图标为 egui 纹理。

use std::collections::HashMap;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use windows::core::HSTRING;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, GetIconInfo, GetSystemMetrics, HICON, ICONINFO, SM_CXICON, SM_CXSMICON,
};

/// 任务栏、Alt-Tab 和托盘共用的方案 A 晴空圆角四格图标（64×64 抗锯齿）。
pub fn brand_icon_rgba() -> (u32, u32, Vec<u8>) {
    brand_icon_rgba_sized(64)
}

/// 按指定边长渲染方案 A 晴空圆角四格 RGBA 像素，使用超采样抗锯齿。
fn brand_icon_rgba_sized(size: u32) -> (u32, u32, Vec<u8>) {
    let size = size.max(16);
    let ss: u32 = if size <= 32 { 6 } else { 4 };
    let inv_ss2 = 1.0 / (ss * ss) as f32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_a = 0.0f32;
            for sy in 0..ss {
                let v = ((y as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32) * 128.0;
                for sx in 0..ss {
                    let u = ((x as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32) * 128.0;
                    let [r, g, b, a] = sample_scheme_a(u, v);
                    sum_r += r * a;
                    sum_g += g * a;
                    sum_b += b * a;
                    sum_a += a;
                }
            }
            let alpha = sum_a * inv_ss2;
            if alpha > 0.0 {
                let i = ((y * size + x) * 4) as usize;
                rgba[i] = (sum_r / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[i + 1] = (sum_g / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[i + 2] = (sum_b / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[i + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (size, size, rgba)
}

/// 在 128×128 矢量坐标系中采样方案 A 颜色（晴空蓝对角渐变底 + 柔光描边 + 亮角四格）。
fn sample_scheme_a(u: f32, v: f32) -> [f32; 4] {
    if sd_rounded_box(u, v, 6.0, 6.0, 116.0, 116.0, 28.0) > 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let t = (((u - 6.0) + (v - 6.0)) / 232.0).clamp(0.0, 1.0);
    let mut px = [
        lerp(59.0, 29.0, t),
        lerp(130.0, 78.0, t),
        lerp(246.0, 216.0, t),
        1.0,
    ];
    if sd_rounded_box(u, v, 7.0, 7.0, 114.0, 114.0, 27.0).abs() <= 1.0 {
        px = blend_over(px, 255.0, 255.0, 255.0, 0.22);
    }
    if sd_rounded_box(u, v, 28.0, 28.0, 32.0, 32.0, 9.0) <= 0.0 {
        px = blend_over(px, 255.0, 255.0, 255.0, 1.0);
    }
    if sd_rounded_box(u, v, 68.0, 28.0, 32.0, 32.0, 9.0) <= 0.0 {
        let gt = (((u - 68.0) + (v - 28.0)) / 64.0).clamp(0.0, 1.0);
        px = blend_over(
            px,
            lerp(125.0, 56.0, gt),
            lerp(211.0, 189.0, gt),
            lerp(252.0, 248.0, gt),
            1.0,
        );
    }
    if sd_rounded_box(u, v, 28.0, 68.0, 32.0, 32.0, 9.0) <= 0.0 {
        px = blend_over(px, 255.0, 255.0, 255.0, 0.45);
    }
    if sd_rounded_box(u, v, 68.0, 68.0, 32.0, 32.0, 9.0) <= 0.0 {
        px = blend_over(px, 255.0, 255.0, 255.0, 1.0);
    }
    px
}

/// 计算点到圆角矩形的有符号距离（内部 <= 0）。
fn sd_rounded_box(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5 - r;
    let hy = h * 0.5 - r;
    let qx = (px - cx).abs() - hx;
    let qy = (py - cy).abs() - hy;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// 线性插值。
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 标准 Porter-Duff source-over 混色。
fn blend_over(dst: [f32; 4], sr: f32, sg: f32, sb: f32, sa: f32) -> [f32; 4] {
    let da = dst[3];
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    [
        (sr * sa + dst[0] * da * (1.0 - sa)) / out_a,
        (sg * sa + dst[1] * da * (1.0 - sa)) / out_a,
        (sb * sa + dst[2] * da * (1.0 - sa)) / out_a,
        out_a,
    ]
}

/// 按系统大、小图标尺寸直接渲染窗口图标。调用方负责销毁。
pub fn brand_window_icons() -> Option<(HICON, HICON)> {
    let big = unsafe { GetSystemMetrics(SM_CXICON) }.max(16) as u32;
    let small = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let (_, _, big_rgba) = brand_icon_rgba_sized(big);
    let (_, _, small_rgba) = brand_icon_rgba_sized(small);
    Some((
        rgba_to_hicon(&big_rgba, big)?,
        rgba_to_hicon(&small_rgba, small)?,
    ))
}

/// 把同尺寸 RGBA 像素建成带透明蒙版的图标。
fn rgba_to_hicon(src: &[u8], size: u32) -> Option<HICON> {
    let mut color = vec![0u8; (size * size * 4) as usize];
    let mut mask = vec![0u8; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            color[idx] = src[idx + 2];
            color[idx + 1] = src[idx + 1];
            color[idx + 2] = src[idx];
            color[idx + 3] = src[idx + 3];
            mask[(y * size + x) as usize] = if src[idx + 3] < 128 { 1 } else { 0 };
        }
    }
    let icon = unsafe {
        CreateIcon(
            None,
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            color.as_ptr(),
        )
    };
    icon.ok()
}

/// 图标纹理缓存，避免每帧重复调用 Shell API。
#[derive(Default)]
pub struct IconCache {
    /// 按路径缓存提取结果；`None` 表示提取失败，调用方回退到文字徽章。
    entries: HashMap<PathBuf, Option<TextureHandle>>,
}

impl IconCache {
    /// 获取或首次加载指定路径的图标纹理。
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<&TextureHandle> {
        if !self.entries.contains_key(path) {
            let handle = extract_rgba_icon(path).map(|(w, h, rgba)| {
                let image = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                let name = format!("icon:{}", path.display());
                ctx.load_texture(name, image, TextureOptions::LINEAR)
            });
            self.entries.insert(path.to_path_buf(), handle);
        }
        self.entries.get(path).and_then(|opt| opt.as_ref())
    }
}

/// 通过 `SHGetFileInfoW` 提取路径的大号图标（通常 32×32），返回 `(宽, 高, RGBA 像素)`。
fn extract_rgba_icon(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let wide_path = HSTRING::from(path.as_os_str());
    let mut info = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            &wide_path,
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if res == 0 || info.hIcon.is_invalid() {
        return None;
    }

    let hicon = info.hIcon;
    let pixels = icon_to_rgba(hicon);
    unsafe {
        let _ = DestroyIcon(hicon);
    }
    pixels
}

/// 将 `HICON` 的位图数据读出为 RGBA 像素数组，并在退出前释放 GDI 资源。
fn icon_to_rgba(hicon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<(usize, usize, Vec<u8>)> {
    let mut icon_info = ICONINFO::default();
    unsafe { GetIconInfo(hicon, &mut icon_info).ok()? };

    let result = (|| {
        if icon_info.hbmColor.is_invalid() {
            return None;
        }
        let mut bmp = BITMAP::default();
        let written = unsafe {
            GetObjectW(
                HGDIOBJ(icon_info.hbmColor.0),
                size_of::<BITMAP>() as i32,
                Some((&mut bmp as *mut BITMAP).cast()),
            )
        };
        if written == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return None;
        }

        let width = bmp.bmWidth as usize;
        let height = bmp.bmHeight as usize;
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bmp.bmWidth,
                biHeight: -bmp.bmHeight, // 负高度表示自顶向下扫描行，避免上下翻转
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut rgba = vec![0u8; width * height * 4];
        let hdc = unsafe { GetDC(None) };
        if hdc.is_invalid() {
            return None;
        }
        let lines = unsafe {
            GetDIBits(
                hdc,
                icon_info.hbmColor,
                0,
                bmp.bmHeight as u32,
                Some(rgba.as_mut_ptr().cast()),
                &mut bi,
                DIB_RGB_COLORS,
            )
        };

        // 如果所有像素 Alpha 都为 0（部分旧图标），尝试用掩码位图恢复透明度。
        let all_transparent = rgba.chunks_exact(4).all(|px| px[3] == 0);
        if lines > 0 && all_transparent && !icon_info.hbmMask.is_invalid() {
            let mut mask = vec![0u8; width * height * 4];
            let mask_lines = unsafe {
                GetDIBits(
                    hdc,
                    icon_info.hbmMask,
                    0,
                    bmp.bmHeight as u32,
                    Some(mask.as_mut_ptr().cast()),
                    &mut bi,
                    DIB_RGB_COLORS,
                )
            };
            if mask_lines > 0 {
                for (px, m) in rgba.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                    px[3] = if m[0] > 0 { 0 } else { 255 };
                }
            }
        }

        unsafe {
            let _ = ReleaseDC(None, hdc);
        }
        if lines == 0 {
            return None;
        }

        // BGRA -> RGBA
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Some((width, height, rgba))
    })();

    unsafe {
        if !icon_info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(icon_info.hbmColor.0));
        }
        if !icon_info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(icon_info.hbmMask.0));
        }
    }
    result
}
