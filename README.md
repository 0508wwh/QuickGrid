# QuickGrid

基于 **Rust + eframe / egui 0.38** 的轻量桌面快捷启动与工具箱，支持跟随 Windows 浅色/深色主题与多套配色方案、任务栏左键双击或全局热键呼出、系统托盘驻留，并内置 **Gemini / Antigravity 代理工具（mihomo TUN 分流）**。

## 使用

- 顶部切换程序、文件夹、文件和最近记录；右侧进入 Gemini 代理或设置。程序、文件夹、文件页支持按类别子标签筛选，支持在类别栏原位「＋ 新建分类」、双击或右键类别标签原位「重命名分类 / 删除分类」。
- 在当前分类按名称、类别或路径搜索，回车打开第一项。单击图标打开成功后自动隐藏，Esc 隐藏窗口。
- 悬停查看完整名称、类别和路径；点卡片右上角的「…」或右键卡片可打开、原位重命名（仅修改显示名称，不改磁盘文件）、移动/新建分类或从列表移除快捷项（不删除磁盘文件）。最近页按打开顺序排列，不提供移除。
- 在「设置 → 外观与主题」中可切换外观模式（跟随 Windows / 浅色 / 深色）与配色方案（晴空蓝、森氧绿、暖阳橙、星雾紫、石墨灰），实时生效并持久化保存。
- 在「设置 → 窗口与托盘」中可开启或关闭 Windows 开机自启动（写入当前用户 `Run` 注册表项，登录后以 `--silent` 静默驻留托盘）。
- 默认在鼠标位于主屏或副屏任务栏时，左键双击任务栏（可在设置页切换为键盘热键/同时启用）或单击托盘图标切换窗口。右键托盘选择「退出」可结束程序。

## 目录结构

```text
.
├── Cargo.toml
├── Cargo.lock
├── README.md
├── docs/
│   └── 调研-桌面快捷工具.md       # 早期方案调研记录
└── src/
    ├── main.rs                    # 入口、单实例、日志初始化、窗口配置
    ├── app/                       # 主窗口与 UI 层
    │   ├── mod.rs                 # LauncherApp 窗口壳、顶部分类、路由、搜索与快捷网格
    │   ├── theme.rs               # 动态主题系统（跟随 Windows 浅/深色 + 多套配色色板与 Visuals）
    │   └── widgets.rs             # 通用按钮、状态点、空状态、底栏等控件
    ├── core/                      # 核心基础与系统集成层
    │   ├── mod.rs
    │   ├── autostart.rs           # Windows 开机自启动（当前用户 Run 注册表项 + 静默启动）
    │   ├── config.rs              # 快捷项配置 (config.toml)
    │   ├── hotkey.rs              # 全局热键解析与注册
    │   ├── icon.rs                # 从 Windows Shell 提取程序/文件真实图标
    │   ├── launch.rs              # ShellExecute 打开、提权启动、显示器 DPI
    │   ├── single_instance.rs     # 单实例互斥与窗口激活
    │   ├── taskbar_trigger.rs     # 任务栏左键双击唤出监听
    │   └── tray.rs                # 系统托盘与退出菜单
    └── tools/                     # 「其他工具」内置工具模块
        ├── mod.rs
        └── proxy/
            ├── mod.rs
            ├── engine.rs          # 订阅解析、mihomo 配置生成、内核启停与 HTTP 控制器
            └── view.rs            # Gemini 代理页面（异步后台线程 + 实时日志）
```

## 运行数据目录

- 快捷项配置与日志：`%APPDATA%\QuickGrid\`（首次启动时若本机存在旧版 `%APPDATA%\Kuaijie\` 且尚未创建新目录，会自动将 `config.toml` 与 `proxy\` 复制迁移到新目录，原旧目录保持不变）
- 代理工具内核与缓存：`%APPDATA%\QuickGrid\proxy\`（`core\mihomo.exe`、`core\wintun.dll`、`core\config.yaml`、`settings.json`、`sub_cache.yaml`、`userinfo.txt`、`mihomo.log`）

> 首次启动代理时，若 `%APPDATA%\QuickGrid\proxy\core\` 缺少 `mihomo.exe` / `wintun.dll`，会依次尝试从程序同目录 `data\core` 复制，或自动解压构建期内嵌的压缩内核，单文件拷贝到其他电脑也可直接使用。

## 构建与测试

```powershell
# 在 Visual Studio Developer PowerShell (x64) 或已加载 MSVC 环境的终端中执行：
cargo test
cargo build --release
```

仓库 `assets\core` 目录已内置预压缩的 `mihomo.exe.gz` 与 `wintun.dll.gz`，任意电脑拉取代码后直接构建即可生成包含内嵌内核的单文件 `target\release\QuickGrid.exe`。构建脚本按 `QUICKGRID_CORE_DIR` → `assets\core`（原始文件优先于 `.gz`） → `%APPDATA%\QuickGrid\proxy\core` 顺序查找内核文件。
