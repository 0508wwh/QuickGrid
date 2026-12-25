//! 用系统壳打开程序、快捷方式、文件夹，以及提权启动子进程。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HANDLE, POINT, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::Shell::{IShellLinkW, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, SW_HIDE, SW_SHOWNORMAL,
};

/// 打开路径。成功只表示系统接受了请求，不表示目标进程已经出现。
pub fn open_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("目标不存在：{}", path.display()));
    }
    let operation = HSTRING::from("open");
    let file = HSTRING::from(path.as_os_str());
    // 打开可执行文件或普通文件时以所在目录作为工作目录，避免依赖相对路径的程序启动异常。
    let work_dir = if path.is_file() {
        path.parent().map(|dir| HSTRING::from(dir.as_os_str()))
    } else {
        None
    };
    let code = unsafe {
        if let Some(dir) = work_dir.as_ref() {
            ShellExecuteW(None, &operation, &file, None, dir, SW_SHOWNORMAL)
        } else {
            ShellExecuteW(None, &operation, &file, None, None, SW_SHOWNORMAL)
        }
    };
    // ShellExecute 用返回值小于等于 32 表示失败，不是标准句柄。
    let raw = code.0 as isize;
    if raw <= 32 {
        return Err(format!("系统无法打开 {}（代码 {raw}）", path.display()));
    }
    Ok(())
}

/// 以管理员权限无窗口启动可执行文件。用户取消 UAC 时返回错误说明。
pub fn run_as_hidden(path: &Path, args: &str, working_dir: &Path) -> Result<(), String> {
    // 后台线程调用 ShellExecuteW 前初始化 STA COM，避免部分系统上 Shell 扩展或 UAC 提权卡死。
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = ComGuard(hr.is_ok());

    // 传入当前前台窗口作为父句柄，防止 UAC 弹窗被置顶窗口遮挡而只闪烁在任务栏。
    let hwnd = unsafe { GetForegroundWindow() };
    let parent = if hwnd.0.is_null() { None } else { Some(hwnd) };
    let operation = HSTRING::from("runas");
    let file = HSTRING::from(path.as_os_str());
    let params = HSTRING::from(args);
    let dir = HSTRING::from(working_dir.as_os_str());
    let code = unsafe { ShellExecuteW(parent, &operation, &file, &params, &dir, SW_HIDE) };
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

/// 打开路径所在文件夹；若目标是文件则在资源管理器中选中它。
pub fn open_parent_dir(path: &Path) -> Result<(), String> {
    if path.is_file() {
        let explorer = HSTRING::from("explorer.exe");
        let args = HSTRING::from(format!("/select,\"{}\"", path.display()));
        let code = unsafe { ShellExecuteW(None, None, &explorer, &args, None, SW_SHOWNORMAL) };
        let raw = code.0 as isize;
        if raw > 32 {
            return Ok(());
        }
    }
    let dir = if path.is_dir() {
        path
    } else {
        path.parent()
            .ok_or_else(|| format!("无法确定父目录：{}", path.display()))?
    };
    open_path(dir)
}

/// 当前光标所在显示器的居中弹出坐标，单位是逻辑点。
pub fn cursor_monitor_center_pos(window_size: (f32, f32)) -> Option<(f32, f32)> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok()? };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let rect = monitor_rect(monitor)?;
    let dpi = monitor_dpi(monitor).unwrap_or(96);
    let scale = dpi as f32 / 96.0;
    let left = rect.left as f32 / scale;
    let top = rect.top as f32 / scale;
    let work_w = (rect.right - rect.left) as f32 / scale;
    let work_h = (rect.bottom - rect.top) as f32 / scale;
    let x = left + ((work_w - window_size.0) * 0.5).max(16.0);
    let y = top + ((work_h - window_size.1) * 0.5).max(16.0);
    Some((x, y))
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

/// 带启动参数时需保留 `.lnk` 的通用宿主程序（如 UWP 启动器、命令行环境脚本等）。
const GENERIC_HOST_EXES: &[&str] = &[
    "explorer.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "control.exe",
    "rundll32.exe",
    "msiexec.exe",
    "mmc.exe",
    "python.exe",
    "pythonw.exe",
    "wscript.exe",
    "cscript.exe",
    "conhost.exe",
    "wt.exe",
];

/// 将程序路径规范化为目标 `.exe`。
/// 若输入为 `.lnk` 且指向存在的具体 `.exe`（非带参数的通用宿主），返回目标 `.exe` 路径；否则原样返回。
pub fn normalize_app_path(path: &Path) -> PathBuf {
    let is_lnk = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if !is_lnk {
        return path.to_path_buf();
    }
    let Some((target, args)) = resolve_shortcut_target(path) else {
        return path.to_path_buf();
    };
    if should_replace_lnk_with_exe(&target, &args) {
        target
    } else {
        path.to_path_buf()
    }
}

/// 判断快捷方式目标是否适合替换为直接指向 `.exe`。
fn should_replace_lnk_with_exe(target: &Path, args: &str) -> bool {
    if !target.is_file() {
        return false;
    }
    let is_exe = target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return false;
    }
    if !args.trim().is_empty() {
        let file_name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if GENERIC_HOST_EXES
            .iter()
            .any(|host| file_name.eq_ignore_ascii_case(host))
        {
            return false;
        }
    }
    true
}

/// 通过 Windows Shell COM (`IShellLinkW`) 读取 `.lnk` 快捷方式的目标路径与参数。
pub fn resolve_shortcut_target(path: &Path) -> Option<(PathBuf, String)> {
    if !path.is_file() {
        return None;
    }
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return None;
    };
    let _com_guard = ComGuard(should_uninit);

    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()? };
    let persist: IPersistFile = link.cast().ok()?;
    let wide_path = HSTRING::from(path.as_os_str());
    unsafe { persist.Load(&wide_path, STGM_READ).ok()? };

    let mut target_buf = [0u16; 4096];
    unsafe { link.GetPath(&mut target_buf, std::ptr::null_mut(), 0).ok()? };
    let target_len = target_buf
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(target_buf.len());
    if target_len == 0 {
        return None;
    }
    let target = PathBuf::from(OsString::from_wide(&target_buf[..target_len]));

    let mut args_buf = [0u16; 4096];
    let args = if unsafe { link.GetArguments(&mut args_buf) }.is_ok() {
        let args_len = args_buf
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(args_buf.len());
        String::from_utf16_lossy(&args_buf[..args_len])
            .trim()
            .to_string()
    } else {
        String::new()
    };
    Some((target, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_host_with_args_keeps_lnk_while_regular_app_resolves_to_exe() {
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        let explorer = Path::new(r"C:\Windows\explorer.exe");
        if notepad.is_file() {
            assert!(should_replace_lnk_with_exe(notepad, ""));
            assert!(should_replace_lnk_with_exe(
                notepad,
                "--source-shortcut-location=start-menu"
            ));
        }
        if explorer.is_file() {
            assert!(!should_replace_lnk_with_exe(
                explorer,
                "shell:AppsFolder\\OpenAI.Codex!App"
            ));
            assert!(should_replace_lnk_with_exe(explorer, ""));
        }
    }
}
