//! QuickGrid：热键呼出面板，集成程序/文件夹/文件快捷启动与内置工具。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod core;
mod tools;

use app::LauncherApp;
use core::{config, single_instance};

/// 日志单文件最大大小（2 MB），超出时自动轮转为 `.1`。
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

fn main() -> eframe::Result {
    init_log();
    let _instance = match single_instance::acquire() {
        Some(lock) => lock,
        None => {
            single_instance::activate_existing();
            return Ok(());
        }
    };

    let start_hidden = core::autostart::is_silent_launch();
    let initial_config = config::Config::load(&config::config_path());
    let initial_size = initial_config
        .window_size
        .map(|[w, h]| [w.clamp(780.0, 2400.0), h.clamp(520.0, 1600.0)])
        .unwrap_or([1040.0, 680.0]);

    let (width, height, rgba) = core::icon::brand_icon_rgba();
    let viewport = egui::ViewportBuilder::default()
        .with_title("QuickGrid")
        .with_inner_size(initial_size)
        .with_min_inner_size([780.0, 520.0])
        .with_decorations(false)
        .with_always_on_top()
        .with_visible(!start_hidden)
        .with_taskbar(true)
        .with_icon(egui::IconData { rgba, width, height })
        .with_app_id("QuickGrid.Launcher");
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "QuickGrid",
        options,
        Box::new(move |cc| Ok(Box::new(LauncherApp::new(cc, initial_config, !start_hidden)))),
    )
}

/// 日志写到程序数据目录，支持自动轮转，且仅在新建空文件时写入 UTF-8 BOM。
fn init_log() {
    use std::fs::OpenOptions;
    use std::io::Write;
    use tracing_subscriber::fmt;

    let dir = config::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log_path = dir.join("quickgrid.log");
    if let Ok(meta) = std::fs::metadata(&log_path) {
        if meta.len() >= MAX_LOG_BYTES {
            let backup = dir.join("quickgrid.log.1");
            let _ = std::fs::remove_file(&backup);
            let _ = std::fs::rename(&log_path, &backup);
        }
    }
    let is_empty = std::fs::metadata(&log_path).map_or(true, |m| m.len() == 0);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    if let Some(mut file) = file {
        if is_empty {
            let _ = file.write_all(&[0xEF, 0xBB, 0xBF]);
        }
        let _ = fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}
