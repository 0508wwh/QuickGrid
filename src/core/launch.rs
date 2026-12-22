//! 用系统壳打开程序、快捷方式、文件夹，以及提权启动子进程。

use std::path::Path;

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, POINT, RECT};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SW_HIDE, SW_SHOWNORMAL};

/// 打开路径。成功只表示系统接受了请求，不表示目标进程已经出现。
pub fn open_path(path: &Path) -> Result<(), String> {
    let operation = HSTRING::from("open");
    let file = HSTRING::from(path.as_os_str());
    let code = unsafe { ShellExecuteW(None, &operation, &file, None, None, SW_SHOWNORMAL) };
    // ShellExecute 用返回值小于等于 32 表示失败，不是标准句柄。
    let raw = code.0 as isize;
    if raw <= 32 {
        return Err(format!("系统无法打开 {}（代码 {raw}）", path.display()));
    }
    Ok(())
}

/// 以管理员权限无窗口启动可执行文件。用户取消 UAC 时返回错误说明。
pub fn run_as_hidden(path: &Path, args: &str, working_dir: &Path) -> Result<(), String> {
    let operation = HSTRING::from("runas");
    let file = HSTRING::from(path.as_os_str());
    let params = HSTRING::from(args);
    let dir = HSTRING::from(working_dir.as_os_str());
    let code = unsafe { ShellExecuteW(None, &operation, &file, &params, &dir, SW_HIDE) };
    let raw = code.0 as isize;
    if raw <= 32 {
        if raw == 5 {
            return Err("已取消或拒绝管理员权限授权".to_string());
        }
        return Err(format!("提权启动失败：{}（代码 {raw}）", path.display()));
    }
    Ok(())
}

/// 判断当前进程是否已具备管理员权限。
pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_ok();
    if !ok {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
    let info_ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size,
            &mut size,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(token) };
    info_ok && elevation.TokenIsElevated != 0
}

/// 当前光标所在显示器的工作区左上角，单位是逻辑点。
pub fn cursor_monitor_origin() -> Option<(f32, f32)> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok()? };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let rect = monitor_rect(monitor)?;
    let dpi = monitor_dpi(monitor).unwrap_or(96);
    let scale = dpi as f32 / 96.0;
    Some((rect.left as f32 / scale, rect.top as f32 / scale))
}

/// 读取显示器工作区。失败时返回空。
fn monitor_rect(monitor: HMONITOR) -> Option<RECT> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info).ok().ok()? };
    Some(info.rcWork)
}

/// 读取显示器 DPI。失败时由调用方使用 96。
fn monitor_dpi(monitor: HMONITOR) -> Option<u32> {
    use windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI;
    let mut x = 0;
    let mut y = 0;
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok()? };
    Some(x)
}
