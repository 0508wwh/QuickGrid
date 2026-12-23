//! QuickGrid：热键呼出面板，集成程序/文件夹/文件快捷启动与内置工具。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod core;
mod tools;

use app::LauncherApp;
use core::{config, single_instance};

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
    let (width, height, rgba) = core::icon::brand_icon_rgba();
    let viewport = egui::ViewportBuilder::default()
        .with_title("QuickGrid")
        .with_inner_size([1040.0, 680.0])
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
        Box::new(move |cc| Ok(Box::new(LauncherApp::new(cc, !start_hidden)))),
    )
}

/// 日志写到程序数据目录，便于查看扫描和热键错误。
fn init_log() {
    use std::fs::OpenOptions;
    use std::io::Write;
    use tracing_subscriber::fmt;

    let dir = config::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("quickgrid.log"))
        .ok();
    if let Some(mut file) = file {
        let _ = file.write_all(&[0xEF, 0xBB, 0xBF]);
        let _ = fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}
