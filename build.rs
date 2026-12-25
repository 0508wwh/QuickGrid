//! 构建脚本：嵌入应用图标，并将代理内核压缩载荷内嵌到可执行文件中。

use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use flate2::write::GzEncoder;
use flate2::Compression;

/// 需要内嵌的代理内核文件名。
const CORE_FILES: &[&str] = &["mihomo.exe", "wintun.dll"];

/// 内核源目录类型。
enum CoreSource {
    /// 未压缩的原始二进制文件（构建期 gzip 压缩）。
    Raw(PathBuf),
    /// 预压缩的 `.gz` 载荷（构建期直接复用）。
    Precompressed(PathBuf),
}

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

/// 查找并内嵌 mihomo.exe 与 wintun.dll（支持预压缩 `.gz` 或原始文件），使单文件 exe 在新电脑上可直接运行。
fn embed_proxy_core(manifest_dir: &Path) {
    let Some(source) = find_core_source(manifest_dir) else {
        println!(
            "cargo:warning=未找到代理内核目录（mihomo.exe / wintun.dll 或对应 .gz），本次构建不包含内嵌内核"
        );
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("构建脚本应拿到 OUT_DIR"));
    let mut fingerprint = String::new();
    match source {
        CoreSource::Raw(core_dir) => {
            for name in CORE_FILES {
                let src = core_dir.join(name);
                println!("cargo:rerun-if-changed={}", src.display());
                let dst = out_dir.join(format!("{name}.gz"));
                compress_if_changed(&src, &dst)
                    .unwrap_or_else(|e| panic!("压缩内嵌内核文件 {} 失败：{e}", src.display()));
                let hash = fnv1a_file(&dst)
                    .unwrap_or_else(|e| panic!("计算内核指纹 {} 失败：{e}", dst.display()));
                fingerprint.push_str(&format!("{name}:{hash:016x};"));
            }
        }
        CoreSource::Precompressed(core_dir) => {
            for name in CORE_FILES {
                let src = core_dir.join(format!("{name}.gz"));
                println!("cargo:rerun-if-changed={}", src.display());
                let dst = out_dir.join(format!("{name}.gz"));
                copy_if_changed(&src, &dst)
                    .unwrap_or_else(|e| panic!("复制预压缩内核文件 {} 失败：{e}", src.display()));
                let hash = fnv1a_file(&dst)
                    .unwrap_or_else(|e| panic!("计算内核指纹 {} 失败：{e}", dst.display()));
                fingerprint.push_str(&format!("{name}:{hash:016x};"));
            }
        }
    }
    println!("cargo:rustc-env=QUICKGRID_EMBEDDED_CORE_FINGERPRINT={fingerprint}");
    println!("cargo:rustc-cfg=embedded_proxy_core");
}

/// 计算文件的 64 位 FNV-1a 指纹，用于运行时检测内嵌内核是否升级。
fn fnv1a_file(path: &Path) -> io::Result<u64> {
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}

/// 按优先级查找内核源：QUICKGRID_CORE_DIR > 仓库 assets/core（原始文件优先于 .gz） > %APPDATA%\QuickGrid\proxy\core。
fn find_core_source(manifest_dir: &Path) -> Option<CoreSource> {
    if let Ok(dir) = env::var("QUICKGRID_CORE_DIR") {
        if !dir.trim().is_empty() {
            let path = PathBuf::from(dir);
            if has_raw_core(&path) {
                return Some(CoreSource::Raw(path));
            }
            if has_gz_core(&path) {
                return Some(CoreSource::Precompressed(path));
            }
        }
    }

    let repo_core = manifest_dir.join("assets").join("core");
    if has_raw_core(&repo_core) {
        return Some(CoreSource::Raw(repo_core));
    }
    if has_gz_core(&repo_core) {
        return Some(CoreSource::Precompressed(repo_core));
    }

    if let Ok(appdata) = env::var("APPDATA") {
        let appdata_core = PathBuf::from(appdata).join("QuickGrid").join("proxy").join("core");
        if has_raw_core(&appdata_core) {
            return Some(CoreSource::Raw(appdata_core));
        }
    }
    None
}

/// 判断目录中是否存在完整的未压缩内核文件。
fn has_raw_core(dir: &Path) -> bool {
    CORE_FILES.iter().all(|name| dir.join(name).is_file())
}

/// 判断目录中是否存在完整的预压缩 `.gz` 内核文件。
fn has_gz_core(dir: &Path) -> bool {
    CORE_FILES
        .iter()
        .all(|name| dir.join(format!("{name}.gz")).is_file())
}

/// 生成用于增量构建判定的源文件指纹。
fn file_stamp(src: &Path) -> io::Result<String> {
    let meta = fs::metadata(src)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(format!("{}|{}|{mtime}", src.display(), meta.len()))
}

/// 仅在源文件变更或缓存缺失时执行 gzip 压缩，避免增量构建重复压缩大文件。
fn compress_if_changed(src: &Path, dst: &Path) -> io::Result<()> {
    let stamp = file_stamp(src)?;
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

/// 仅在预压缩文件变更或缓存缺失时复制到 OUT_DIR。
fn copy_if_changed(src: &Path, dst: &Path) -> io::Result<()> {
    let stamp = file_stamp(src)?;
    let stamp_path = dst.with_extension("gz.stamp");
    if dst.is_file() && fs::read_to_string(&stamp_path).ok().as_deref() == Some(stamp.as_str()) {
        return Ok(());
    }

    fs::copy(src, dst)?;
    fs::write(&stamp_path, stamp)?;
    Ok(())
}
