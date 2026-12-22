//! 单实例互斥。第二个进程只负责唤醒已有窗口。

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_APP};

/// 第二实例发给已有窗口的唤醒消息。
pub const WM_ACTIVATE_LAUNCHER: u32 = WM_APP + 21;

/// 窗口标题。查找已有实例时使用。
pub const WINDOW_TITLE: &str = "QuickGrid";

/// 持有互斥体直到进程退出。
pub struct InstanceLock {
    /// 互斥体句柄。
    handle: windows::Win32::Foundation::HANDLE,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// 取得首实例锁。已被占用时返回 `None`。
pub fn acquire() -> Option<InstanceLock> {
    let name = windows::core::w!("Local\\QuickGrid.Launcher.SingleInstance");
    let handle = unsafe { CreateMutexW(None, true, name).ok()? };
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_running {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return None;
    }
    Some(InstanceLock { handle })
}

/// 通知已有窗口显示。找不到窗口时静默返回。
pub fn activate_existing() {
    let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
            if hwnd != HWND::default() {
                let _ = SendMessageW(hwnd, WM_ACTIVATE_LAUNCHER, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
}
