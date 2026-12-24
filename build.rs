//! 构建脚本：嵌入应用图标，并在本机存在代理内核文件时压缩内嵌到可执行文件中。

use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use flate2::write::GzEncoder;
use flate2::Compression;

/// 需要内嵌的代理内核文件名。
const CORE_FILES: &[&str] = &["mihomo.exe", "wintun.dll"];

fn main() {
    println!("cargo:rustc-check-cfg=cfg(embedded_proxy_core)");
    println!("cargo:rerun-if-env-changed=QUICKGRID_CORE_DIR");
    println!("cargo:rerun-if-env-changed=APPDATA");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("构建脚本应拿到清单目录"));
    embed_icon(&manifest_dir);
    embed_proxy_core(&manifest_dir);
}

/// 把快捷格图标写进 exe，资源管理器和任务栏才会显示同一张图。
fn embed_icon(manifest_dir: &Path) {
    let icon = manifest_dir.join("assets").join("quickgrid.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if env::var("CARGO_CFG_TARGET_OS").ok().as_deref() == Some("windows") {
        embed_resource::compile(
            manifest_dir.join("assets").join("quickgrid.rc"),
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("快捷格图标必须写进 exe");
    }
}

/// 查找并压缩内嵌 mihomo.exe 与 wintun.dll，使单文件 exe 在新电脑上可直接运行。
fn embed_proxy_core(manifest_dir: &Path) {
    let Some(core_dir) = find_core_source_dir(manifest_dir) else {
        println!(
            "cargo:warning=未找到代理内核目录（mihomo.exe / wintun.dll），本次构建不包含内嵌内核"
        );
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("构建脚本应拿到 OUT_DIR"));
    for name in CORE_FILES {
        let src = core_dir.join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        let dst = out_dir.join(format!("{name}.gz"));
        compress_if_changed(&src, &dst)
            .unwrap_or_else(|e| panic!("压缩内嵌内核文件 {} 失败：{e}", src.display()));
    }
    println!("cargo:rustc-cfg=embedded_proxy_core");
}

/// 按优先级查找包含完整内核文件的源目录：环境变量 > assets/core > %APPDATA%\QuickGrid\proxy\core。
fn find_core_source_dir(manifest_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = env::var("QUICKGRID_CORE_DIR") {
        if !dir.trim().is_empty() {
            candidates.push(PathBuf::from(dir));
        }
    }
    candidates.push(manifest_dir.join("assets").join("core"));
    if let Ok(appdata) = env::var("APPDATA") {
        candidates.push(PathBuf::from(appdata).join("QuickGrid").join("proxy").join("core"));
    }
    candidates
        .into_iter()
        .find(|dir| CORE_FILES.iter().all(|name| dir.join(name).is_file()))
}

/// 仅在源文件变更或缓存缺失时执行 gzip 压缩，避免增量构建重复压缩大文件。
fn compress_if_changed(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::metadata(src)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stamp = format!("{}|{}|{mtime}", src.display(), meta.len());
    let stamp_path = dst.with_extension("gz.stamp");

    if dst.is_file() && fs::read_to_string(&stamp_path).ok().as_deref() == Some(stamp.as_str()) {
        return Ok(());
    }

    let mut input = File::open(src)?;
    let output = File::create(dst)?;
    let mut encoder = GzEncoder::new(output, Compression::default());
    io::copy(&mut input, &mut encoder)?;
    encoder.finish()?;
    fs::write(&stamp_path, stamp)?;
    Ok(())
}
