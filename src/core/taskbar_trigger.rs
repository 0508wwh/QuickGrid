//! 任务栏左键双击唤出监听（支持主副屏任务栏）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint, GA_ROOT,
};

/// 两次左键点击的最大时间间隔（毫秒）。
const DOUBLE_CLICK_WINDOW_MS: u64 = 500;

/// 两次点击之间允许的最大光标位移（物理像素）。
const MAX_CLICK_MOVE_PX: i32 = 16;

/// 任务栏双击监听共享状态。
struct WatcherState {
    /// 是否启用任务栏双击唤出。
    enabled: AtomicBool,
    /// 本次是否已触发一次待消费的唤出事件。
    triggered: AtomicBool,
    /// 退出标志。
    stop: AtomicBool,
}

/// 后台轮询监听任务栏左键双击，不安装全局鼠标钩子，避免阻塞系统输入。
pub struct TaskbarDoubleClickWatcher {
    /// 后台线程共享状态。
    state: Arc<WatcherState>,
}

/// 双击判定状态机。
#[derive(Default)]
struct DoubleClickDetector {
    /// 上一次落在任务栏上的左键按下时间与坐标。
    last_click: Option<(Instant, (i32, i32))>,
}

impl DoubleClickDetector {
    /// 处理一次左键按下的上升沿；命中任务栏双击时返回 true。
    fn on_left_down(&mut self, now: Instant, pt: (i32, i32), on_taskbar: bool) -> bool {
        if !on_taskbar {
            self.last_click = None;
            return false;
        }
        let window = Duration::from_millis(DOUBLE_CLICK_WINDOW_MS);
        if let Some((prev_time, prev_pt)) = self.last_click {
            if now.saturating_duration_since(prev_time) <= window
                && within_click_tolerance(prev_pt, pt)
            {
                self.last_click = None;
                return true;
            }
        }
        self.last_click = Some((now, pt));
        false
    }

    /// 清空历史点击记录。
    fn reset(&mut self) {
        self.last_click = None;
    }
}

impl TaskbarDoubleClickWatcher {
    /// 启动后台监听线程。
    pub fn start(ctx: egui::Context, enabled: bool) -> Self {
        let state = Arc::new(WatcherState {
            enabled: AtomicBool::new(enabled),
            triggered: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let worker = Arc::clone(&state);
        let _ = thread::Builder::new()
            .name("taskbar-double-click".to_string())
            .spawn(move || run_loop(worker, ctx));
        Self { state }
    }

    /// 动态更新启用状态。
    pub fn update(&self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Release);
        if !enabled {
            self.state.triggered.store(false, Ordering::Release);
        }
    }

    /// 消费一次待处理的唤出事件。
    pub fn take_triggered(&self) -> bool {
        self.state.triggered.swap(false, Ordering::AcqRel)
    }
}

impl Drop for TaskbarDoubleClickWatcher {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
    }
}

/// 后台轮询主循环。
fn run_loop(state: Arc<WatcherState>, ctx: egui::Context) {
    let mut detector = DoubleClickDetector::default();
    let mut prev_down = false;

    while !state.stop.load(Ordering::Acquire) {
        if !state.enabled.load(Ordering::Acquire) {
            detector.reset();
            prev_down = false;
            thread::sleep(Duration::from_millis(60));
            continue;
        }

        let left_down = is_left_button_down();
        if left_down && !prev_down {
            if let Some(pt) = cursor_pos() {
                if detector.on_left_down(Instant::now(), (pt.x, pt.y), is_point_on_taskbar(pt)) {
                    state.triggered.store(true, Ordering::Release);
                    ctx.request_repaint();
                }
            } else {
                detector.reset();
            }
        }

        prev_down = left_down;
        thread::sleep(Duration::from_millis(15));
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

/// 判断两次点击的光标位移是否仍在双击容差范围内。
fn within_click_tolerance(first: (i32, i32), second: (i32, i32)) -> bool {
    (second.0 - first.0).abs() <= MAX_CLICK_MOVE_PX
        && (second.1 - first.1).abs() <= MAX_CLICK_MOVE_PX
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
    fn click_tolerance_rejects_large_movement() {
        assert!(within_click_tolerance((100, 1060), (110, 1068)));
        assert!(within_click_tolerance((100, 1060), (116, 1044)));
        assert!(!within_click_tolerance((100, 1060), (117, 1060)));
        assert!(!within_click_tolerance((100, 1060), (100, 1077)));
    }

    #[test]
    fn detector_triggers_on_double_click_and_resets() {
        let mut detector = DoubleClickDetector::default();
        let t0 = Instant::now();
        // 首次点击不触发。
        assert!(!detector.on_left_down(t0, (500, 1060), true));
        // 间隔内第二次同位置点击触发并清空记录。
        assert!(detector.on_left_down(t0 + Duration::from_millis(250), (504, 1062), true));
        // 紧接着的第三次点击不应再次触发。
        assert!(!detector.on_left_down(t0 + Duration::from_millis(380), (504, 1062), true));
        // 超出时间窗口不触发。
        assert!(!detector.on_left_down(t0 + Duration::from_millis(1200), (504, 1062), true));
        // 非任务栏点击重置状态。
        assert!(!detector.on_left_down(t0 + Duration::from_millis(1300), (500, 500), false));
        assert!(!detector.on_left_down(t0 + Duration::from_millis(1350), (504, 1062), true));
    }
}
