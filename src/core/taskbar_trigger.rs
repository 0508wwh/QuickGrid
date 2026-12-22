//! 任务栏长按鼠标左键唤出监听（支持主副屏任务栏，拖动图标不误触）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint, GA_ROOT,
};

/// 长按期间允许的最大光标位移（物理像素），超过则视为拖动操作并取消唤出。
const MAX_DRAG_PX: i32 = 12;

/// 任务栏长按监听共享状态。
struct WatcherState {
    /// 是否启用任务栏长按唤出。
    enabled: AtomicBool,
    /// 长按触发阈值（毫秒）。
    hold_ms: AtomicU64,
    /// 本次是否已触发一次待消费的唤出事件。
    triggered: AtomicBool,
    /// 退出标志。
    stop: AtomicBool,
}

/// 后台轮询监听任务栏左键长按，不安装全局鼠标钩子，避免阻塞系统输入。
pub struct TaskbarLongPressWatcher {
    /// 后台线程共享状态。
    state: Arc<WatcherState>,
}

/// 监听线程内部按压状态机。
enum PressState {
    /// 未处于任务栏长按计时。
    Idle,
    /// 左键在任务栏上按下并持续计时的状态。
    Holding {
        start_pt: (i32, i32),
        started_at: Instant,
    },
    /// 已触发或因拖动/离开任务栏取消，等待左键松开后复位。
    Suppressed,
}

impl TaskbarLongPressWatcher {
    /// 启动后台监听线程。
    pub fn start(ctx: egui::Context, enabled: bool, hold_ms: u64) -> Self {
        let state = Arc::new(WatcherState {
            enabled: AtomicBool::new(enabled),
            hold_ms: AtomicU64::new(hold_ms),
            triggered: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let worker = Arc::clone(&state);
        let _ = thread::Builder::new()
            .name("taskbar-long-press".to_string())
            .spawn(move || run_loop(worker, ctx));
        Self { state }
    }

    /// 动态更新启用状态与长按时长阈值。
    pub fn update(&self, enabled: bool, hold_ms: u64) {
        self.state.enabled.store(enabled, Ordering::Release);
        self.state.hold_ms.store(hold_ms, Ordering::Release);
        if !enabled {
            self.state.triggered.store(false, Ordering::Release);
        }
    }

    /// 消费一次待处理的唤出事件。
    pub fn take_triggered(&self) -> bool {
        self.state.triggered.swap(false, Ordering::AcqRel)
    }
}

impl Drop for TaskbarLongPressWatcher {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
    }
}

/// 后台轮询主循环。
fn run_loop(state: Arc<WatcherState>, ctx: egui::Context) {
    let mut press_state = PressState::Idle;
    let mut prev_down = false;

    while !state.stop.load(Ordering::Acquire) {
        if !state.enabled.load(Ordering::Acquire) {
            press_state = PressState::Idle;
            prev_down = false;
            thread::sleep(Duration::from_millis(60));
            continue;
        }

        let left_down = is_left_button_down();
        match press_state {
            PressState::Idle => {
                // 仅在左键刚按下的上升沿检测任务栏，避免窗口内拖拽滑入任务栏误触发。
                if left_down && !prev_down {
                    if let Some(pt) = cursor_pos() {
                        if is_point_on_taskbar(pt) {
                            press_state = PressState::Holding {
                                start_pt: (pt.x, pt.y),
                                started_at: Instant::now(),
                            };
                        } else {
                            press_state = PressState::Suppressed;
                        }
                    }
                }
            }
            PressState::Holding { start_pt, started_at } => {
                if !left_down {
                    press_state = PressState::Idle;
                } else if let Some(pt) = cursor_pos() {
                    if !within_drag_tolerance(start_pt, (pt.x, pt.y)) || !is_point_on_taskbar(pt) {
                        press_state = PressState::Suppressed;
                    } else {
                        let threshold = Duration::from_millis(state.hold_ms.load(Ordering::Acquire));
                        if started_at.elapsed() >= threshold {
                            state.triggered.store(true, Ordering::Release);
                            ctx.request_repaint();
                            press_state = PressState::Suppressed;
                        }
                    }
                } else {
                    press_state = PressState::Suppressed;
                }
            }
            PressState::Suppressed => {
                if !left_down {
                    press_state = PressState::Idle;
                }
            }
        }

        prev_down = left_down;
        thread::sleep(Duration::from_millis(20));
    }
}

/// 检测物理鼠标左键当前是否处于按下状态。
fn is_left_button_down() -> bool {
    let bits = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 };
    (bits & 0x8000) != 0
}

/// 读取当前光标物理屏幕坐标。
fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    Some(pt)
}

/// 判断指定屏幕坐标当前是否落在主屏或副屏任务栏上。
fn is_point_on_taskbar(pt: POINT) -> bool {
    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.0.is_null() {
        return false;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let target = if root.0.is_null() { hwnd } else { root };
    window_class_name(target).is_some_and(|name| is_taskbar_class(&name))
}

/// 读取窗口类名。
fn window_class_name(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

/// 判断窗口类名是否为 Windows 主屏或副屏任务栏。
fn is_taskbar_class(name: &str) -> bool {
    matches!(name, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// 判断光标位移是否仍在长按容差范围内。
fn within_drag_tolerance(start: (i32, i32), cur: (i32, i32)) -> bool {
    (cur.0 - start.0).abs() <= MAX_DRAG_PX && (cur.1 - start.1).abs() <= MAX_DRAG_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_primary_and_secondary_taskbar_classes() {
        assert!(is_taskbar_class("Shell_TrayWnd"));
        assert!(is_taskbar_class("Shell_SecondaryTrayWnd"));
        assert!(!is_taskbar_class("Progman"));
        assert!(!is_taskbar_class("CabinetWClass"));
    }

    #[test]
    fn drag_tolerance_cancels_large_movement() {
        assert!(within_drag_tolerance((100, 1060), (108, 1065)));
        assert!(within_drag_tolerance((100, 1060), (112, 1048)));
        assert!(!within_drag_tolerance((100, 1060), (113, 1060)));
        assert!(!within_drag_tolerance((100, 1060), (100, 1073)));
    }
}
