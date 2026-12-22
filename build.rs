//! 把快捷格图标写进 exe，资源管理器和任务栏才会显示同一张图。

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("构建脚本应拿到清单目录");
    let icon = std::path::Path::new(&manifest_dir).join("assets").join("quickgrid.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if std::env::var("CARGO_CFG_TARGET_OS").ok().as_deref() == Some("windows") {
        embed_resource::compile(
            std::path::Path::new(&manifest_dir).join("assets").join("quickgrid.rc"),
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("快捷格图标必须写进 exe");
    }
}
