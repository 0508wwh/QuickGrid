//! 单实例互斥与跨进程唤醒。第二个进程通过命名事件瞬间唤醒已有实例。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use eframe::egui;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_APP};

/// 兼容保留的唤醒消息常量。
pub const WM_ACTIVATE_LAUNCHER: u32 = WM_APP + 21;

/// 窗口标题。
pub const WINDOW_TITLE: &str = "QuickGrid";

/// 跨实例命名事件名称。
const ACTIVATE_EVENT_NAME: PCWSTR = windows::core::w!("Local\\QuickGrid.Launcher.ActivateEvent");

/// 持有互斥体直到进程退出。
pub struct InstanceLock {
    /// 互斥体句柄。
    handle: HANDLE,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// 监听第二实例唤醒信号的后台守卫。
pub struct ActivationWatcher {
    /// 是否收到唤醒信号。
    activated: Arc<AtomicBool>,
    /// 退出标志。
    stop: Arc<AtomicBool>,
}

impl ActivationWatcher {
    /// 启动跨实例唤醒监听线程。
    pub fn start(ctx: egui::Context) -> Self {
        let activated = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let activated_worker = Arc::clone(&activated);
        let stop_worker = Arc::clone(&stop);

        let _ = thread::Builder::new()
            .name("single-instance-activate".to_string())
            .spawn(move || {
                let Ok(event) = (unsafe { CreateEventW(None, false, false, ACTIVATE_EVENT_NAME) })
                else {
                    tracing::warn!("创建单实例唤醒事件失败");
                    return;
                };
                while !stop_worker.load(Ordering::Acquire) {
                    let wait = unsafe { WaitForSingleObject(event, 200) };
                    if wait == WAIT_OBJECT_0 && !stop_worker.load(Ordering::Acquire) {
                        activated_worker.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                }
                unsafe {
                    let _ = CloseHandle(event);
                }
            });

        Self { activated, stop }
    }

    /// 消费一次唤醒信号。
    pub fn take_activated(&self) -> bool {
        self.activated.swap(false, Ordering::AcqRel)
    }
}

impl Drop for ActivationWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        signal_activate_event();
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

/// 通知已有实例显示窗口（优先触发命名事件，兼容发送窗口消息）。
pub fn activate_existing() {
    if signal_activate_event() {
        return;
    }
    let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
            if hwnd != HWND::default() {
                let _ = SendMessageW(hwnd, WM_ACTIVATE_LAUNCHER, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
}

/// 触发命名唤醒事件。成功打开并触发时返回 `true`。
fn signal_activate_event() -> bool {
    let Ok(event) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, ACTIVATE_EVENT_NAME) }) else {
        return false;
    };
    let ok = unsafe { SetEvent(event) }.is_ok();
    unsafe {
        let _ = CloseHandle(event);
    }
    ok
}
