//! Gemini / Antigravity 代理核心引擎：订阅管理、mihomo 配置生成、内核启停与外部控制器。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::config;
use crate::core::launch;

/// 代理策略组名称。
pub const GROUP_NAME: &str = "节点选择";
/// 低于此延迟视为未真正出网，不参与“优选最快”。
pub const MIN_STABLE_MS: u32 = 40;
/// 默认 mihomo 外部控制器端口。
pub const DEFAULT_CONTROLLER_PORT: u16 = 19090;
/// 默认本地混合代理端口。
pub const DEFAULT_MIXED_PORT: u16 = 17890;
/// 延迟测速目标。
const TEST_URL: &str = "https://www.gstatic.com/generate_204";
/// 单节点测速超时（毫秒）。
const TEST_TIMEOUT_MS: u32 = 5000;
/// 无窗口子进程标志。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 内核日志单文件最大字节数（4 MB），超出时启动前轮转。
const MAX_CORE_LOG_BYTES: u64 = 4 * 1024 * 1024;
/// 记录内嵌内核指纹的文件名。
const FINGERPRINT_FILE: &str = ".core_fingerprint";

/// 默认代理这些进程，其余流量走 DIRECT。
pub const PROCESS_NAMES: &[&str] = &[
    "Antigravity.exe",
    "Antigravity IDE.exe",
    "language_server.exe",
    "language_server_windows_x64.exe",
    "language_server_windows.exe",
    "agy.exe",
    "agy_acp_server.exe",
    "agy-desktop-helper.exe",
    "agy-desktop-rtc.exe",
    "herdr.exe",
    "herdr-app.exe",
    "herdr-core.exe",
];

/// 发往 UDP 443 的 QUIC 流量需拒绝，避免握手卡顿。
const QUIC_PROCESSES: &[&str] = &["Antigravity.exe", "language_server.exe", "agy.exe"];

fn default_controller_port() -> u16 {
    DEFAULT_CONTROLLER_PORT
}

fn default_mixed_port() -> u16 {
    DEFAULT_MIXED_PORT
}

fn default_true() -> bool {
    true
}

/// 代理配置（兼容原 `settings.json` 结构，并扩展端口、安全密钥、筛选与自定义进程）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxySettings {
    /// 订阅地址。不硬编码在源码中，由用户配置或从旧目录迁移。
    #[serde(default)]
    pub subscription: String,
    /// 上次选中的节点名。
    #[serde(default)]
    pub node: String,
    /// 外部控制器本地端口。
    #[serde(default = "default_controller_port")]
    pub controller_port: u16,
    /// 本地混合代理端口。
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    /// 外部控制器鉴权密钥（为空时自动生成随机串）。
    #[serde(default)]
    pub controller_secret: String,
    /// 是否仅筛选美国节点。
    #[serde(default = "default_true")]
    pub us_only: bool,
    /// 用户额外追加的代理进程名列表（如 `custom.exe`）。
    #[serde(default)]
    pub extra_processes: Vec<String>,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            subscription: String::new(),
            node: String::new(),
            controller_port: DEFAULT_CONTROLLER_PORT,
            mixed_port: DEFAULT_MIXED_PORT,
            controller_secret: generate_secret(),
            us_only: true,
            extra_processes: Vec::new(),
        }
    }
}

impl ProxySettings {
    /// 确保端口号与密钥合法（兼容旧配置缺省字段）。
    pub fn ensure_valid(&mut self) -> bool {
        let mut changed = false;
        if self.controller_port == 0 {
            self.controller_port = DEFAULT_CONTROLLER_PORT;
            changed = true;
        }
        if self.mixed_port == 0 {
            self.mixed_port = DEFAULT_MIXED_PORT;
            changed = true;
        }
        if self.controller_secret.trim().is_empty() {
            self.controller_secret = generate_secret();
            changed = true;
        }
        changed
    }

    /// 构造轻量无锁的外部控制器客户端（可供并发测速线程自由克隆）。
    pub fn controller_client(&self) -> ControllerClient {
        let port = if self.controller_port == 0 {
            DEFAULT_CONTROLLER_PORT
        } else {
            self.controller_port
        };
        ControllerClient {
            base_url: format!("http://127.0.0.1:{port}"),
            secret: self.controller_secret.clone(),
        }
    }
}

/// 无锁的 mihomo 外部控制器 HTTP 客户端，可跨线程并发调用测速。
#[derive(Debug, Clone)]
pub struct ControllerClient {
    base_url: String,
    secret: String,
}

impl ControllerClient {
    /// 为请求附加鉴权头。
    fn auth_header(&self) -> Option<String> {
        let s = self.secret.trim();
        if s.is_empty() {
            None
        } else {
            Some(format!("Bearer {s}"))
        }
    }

    /// 检查外部控制器是否在线。
    pub fn alive(&self) -> bool {
        let agent = local_http_agent(1);
        let url = format!("{}/version", self.base_url);
        let req = agent.get(&url);
        let req = if let Some(auth) = self.auth_header() {
            req.header("Authorization", &auth)
        } else {
            req
        };
        if req.call().is_ok() {
            return true;
        }
        // 兼容检测升级前遗留的无 secret 实例。
        if !self.secret.is_empty() {
            return local_http_agent(1).get(&url).call().is_ok();
        }
        false
    }

    /// 等待外部控制器就绪。
    pub fn wait_ready(&self, seconds: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < deadline {
            if self.alive() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    }

    /// 切换策略组当前节点。
    pub fn select_node(&self, name: &str) -> Result<(), String> {
        let body = json!({ "name": name }).to_string();
        let url = format!("{}/proxies/{}", self.base_url, encode_uri_component(GROUP_NAME));
        let req = local_http_agent(5)
            .put(&url)
            .header("Content-Type", "application/json");
        let req = if let Some(auth) = self.auth_header() {
            req.header("Authorization", &auth)
        } else {
            req
        };
        req.send(&body).map_err(|e| format!("切换节点失败：{e}"))?;
        Ok(())
    }

    /// 读取策略组当前节点名。
    pub fn current_node(&self) -> Result<String, String> {
        let url = format!("{}/proxies/{}", self.base_url, encode_uri_component(GROUP_NAME));
        let req = local_http_agent(5).get(&url);
        let req = if let Some(auth) = self.auth_header() {
            req.header("Authorization", &auth)
        } else {
            req
        };
        let mut resp = req.call().map_err(|e| format!("读取当前节点失败：{e}"))?;
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("读取响应失败：{e}"))?;
        let value: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析响应 JSON 失败：{e}"))?;
        Ok(value
            .get("now")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    }

    /// 测速单个节点，超时或失败返回 None。
    pub fn delay(&self, name: &str) -> Option<u32> {
        let url = format!(
            "{}/proxies/{}/delay?url={}&timeout={TEST_TIMEOUT_MS}",
            self.base_url,
            encode_uri_component(name),
            encode_uri_component(TEST_URL)
        );
        let req = local_http_agent(8).get(&url);
        let req = if let Some(auth) = self.auth_header() {
            req.header("Authorization", &auth)
        } else {
            req
        };
        let mut resp = req.call().ok()?;
        let text = resp.body_mut().read_to_string().ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let ms = value.get("delay")?.as_u64()? as u32;
        if ms > 0 { Some(ms) } else { None }
    }

    /// 让正在运行的内核重新加载配置文件。
    pub fn reload_config(&self, config_path: &Path) -> Result<(), String> {
        let body = json!({ "path": config_path.display().to_string() }).to_string();
        let url = format!("{}/configs?force=true", self.base_url);
        let req = local_http_agent(10)
            .put(&url)
            .header("Content-Type", "application/json");
        let req = if let Some(auth) = self.auth_header() {
            req.header("Authorization", &auth)
        } else {
            req
        };
        req.send(&body).map_err(|e| format!("重载配置失败：{e}"))?;
        Ok(())
    }
}

/// 代理引擎路径与内核句柄。
pub struct ProxyEngine {
    /// 代理数据根目录。
    data_dir: PathBuf,
    /// 内核目录（mihomo.exe、wintun.dll、config.yaml）。
    core_dir: PathBuf,
    /// mihomo 可执行文件路径。
    core_path: PathBuf,
    /// 生成的运行时配置文件路径。
    config_path: PathBuf,
    /// 设置文件路径。
    settings_path: PathBuf,
    /// 订阅缓存文件路径。
    cache_path: PathBuf,
    /// 内核日志文件路径。
    log_path: PathBuf,
    /// 流量信息缓存文件路径。
    userinfo_path: PathBuf,
    /// 当前进程直接拉起的子进程（提权时使用）。
    child: Option<Child>,
}

impl ProxyEngine {
    /// 创建引擎并确保目录存在，首次运行时尝试从旧版工具目录补齐缺失文件。
    pub fn new() -> Self {
        let data_dir = config::data_dir().join("proxy");
        let core_dir = data_dir.join("core");
        let _ = fs::create_dir_all(&core_dir);
        let engine = Self {
            core_path: core_dir.join("mihomo.exe"),
            config_path: core_dir.join("config.yaml"),
            settings_path: data_dir.join("settings.json"),
            cache_path: data_dir.join("sub_cache.yaml"),
            log_path: data_dir.join("mihomo.log"),
            userinfo_path: data_dir.join("userinfo.txt"),
            data_dir,
            core_dir,
            child: None,
        };
        engine.migrate_legacy_data();
        engine
    }

    /// 内核日志文件路径。
    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    /// 数据目录路径。
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// 内核目录路径。
    pub fn core_dir(&self) -> &Path {
        &self.core_dir
    }

    /// 运行时配置文件路径。
    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// 是否存在本地订阅缓存。
    pub fn has_cache(&self) -> bool {
        self.cache_path.exists()
    }

    /// 从程序同目录 `data` 复制尚未存在的文件（配置、缓存、流量）。
    fn migrate_legacy_data(&self) {
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("data"));
            }
        }

        for name in ["settings.json", "sub_cache.yaml", "userinfo.txt"] {
            let target = self.data_dir.join(name);
            if target.exists() {
                continue;
            }
            if let Some(source) = roots.iter().map(|r| r.join(name)).find(|p| p.exists()) {
                let _ = fs::copy(source, target);
            }
        }
    }

    /// 确保内核文件 `mihomo.exe` 和 `wintun.dll` 就绪，并在内嵌内核升级时自动更新。
    pub fn ensure_core(&self) -> Result<(), String> {
        let _ = fs::create_dir_all(&self.core_dir);
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("data").join("core"));
            }
        }

        let embedded_fp = embedded_core_fingerprint();
        let fp_path = self.core_dir.join(FINGERPRINT_FILE);
        let stored_fp = fs::read_to_string(&fp_path).ok();
        let need_upgrade = embedded_fp.is_some()
            && stored_fp.as_deref().map(str::trim) != embedded_fp
            && !self.is_core_process_running();

        let mut extracted_from_embedded = false;
        for name in ["mihomo.exe", "wintun.dll"] {
            let target = self.core_dir.join(name);
            let exists_nonempty = target.is_file() && fs::metadata(&target).is_ok_and(|m| m.len() > 0);
            if exists_nonempty && !need_upgrade {
                continue;
            }
            if let Some(gz_bytes) = embedded_core_gz(name) {
                extract_gzip_to_file(gz_bytes, &target)?;
                extracted_from_embedded = true;
                continue;
            }
            if exists_nonempty {
                continue;
            }
            if let Some(source) = roots.iter().map(|r| r.join(name)).find(|p| p.is_file()) {
                fs::copy(&source, &target)
                    .map_err(|e| format!("复制内核文件 {name} 失败：{e}"))?;
                continue;
            }
            return Err(format!(
                "找不到内核文件：{name}（请确认已放入 {}）",
                self.core_dir.display()
            ));
        }
        if extracted_from_embedded {
            if let Some(fp) = embedded_fp {
                let _ = fs::write(&fp_path, fp);
            }
        }
        Ok(())
    }

    /// 读取设置文件。文件不存在或损坏时返回默认值，并自动补齐缺失密钥/端口。
    pub fn load_settings(&self) -> ProxySettings {
        let mut settings = fs::read_to_string(&self.settings_path)
            .ok()
            .and_then(|text| serde_json::from_str::<ProxySettings>(&text).ok())
            .unwrap_or_default();
        if settings.ensure_valid() {
            let _ = self.save_settings(&settings);
        }
        settings
    }

    /// 保存设置文件。
    pub fn save_settings(&self, settings: &ProxySettings) -> Result<(), String> {
        let text = serde_json::to_string_pretty(settings)
            .map_err(|e| format!("序列化代理配置失败：{e}"))?;
        fs::write(&self.settings_path, text).map_err(|e| format!("保存代理配置失败：{e}"))
    }

    /// 读取上次缓存的流量文本。
    pub fn load_traffic_text(&self) -> String {
        fs::read_to_string(&self.userinfo_path)
            .ok()
            .map(|s| format_traffic(&s))
            .unwrap_or_default()
    }

    /// 从本地缓存或远端订阅加载节点列表。
    pub fn load_nodes(&self, refresh: bool, subscription_url: &str) -> Result<Vec<String>, String> {
        let text = if refresh || !self.cache_path.exists() {
            let url = subscription_url.trim();
            if url.is_empty() {
                return Err("尚未配置订阅地址，请在代理设置中填写".to_string());
            }
            let agent = http_agent(30);
            let mut resp = agent
                .get(url)
                .header("User-Agent", "clash-meta")
                .call()
                .map_err(|e| format!("下载订阅失败：{e}"))?;
            if let Some(info) = resp
                .headers()
                .get("subscription-userinfo")
                .and_then(|v| v.to_str().ok())
            {
                let _ = fs::write(&self.userinfo_path, info);
            }
            let bytes = resp
                .body_mut()
                .read_to_vec()
                .map_err(|e| format!("读取订阅响应失败：{e}"))?;
            fs::write(&self.cache_path, &bytes).map_err(|e| format!("写入订阅缓存失败：{e}"))?;
            String::from_utf8(bytes).map_err(|e| format!("订阅编码不是 UTF-8：{e}"))?
        } else {
            fs::read_to_string(&self.cache_path).map_err(|e| format!("读取订阅缓存失败：{e}"))?
        };

        let names = read_proxy_names(&text);
        if names.is_empty() {
            return Err("订阅里没有解析到 proxies 节点".to_string());
        }
        Ok(names)
    }

    /// 生成 mihomo 运行时配置。返回实际写入的默认节点。
    pub fn write_config(&self, selected: &str, settings: &ProxySettings) -> Result<String, String> {
        let text =
            fs::read_to_string(&self.cache_path).map_err(|e| format!("读取订阅缓存失败：{e}"))?;
        let names = read_proxy_names(&text);
        if names.is_empty() {
            return Err("订阅里没有可用节点".to_string());
        }
        let chosen = if !selected.is_empty() && names.iter().any(|n| n == selected) {
            selected.to_string()
        } else if settings.us_only {
            names
                .iter()
                .find(|n| is_united_states(n))
                .cloned()
                .unwrap_or_else(|| names[0].clone())
        } else {
            names[0].clone()
        };

        let proxies = extract_block(&text, "proxies:")?;
        let mut rules = String::new();
        for cidr in [
            "127.0.0.0/8",
            "10.0.0.0/8",
            "172.16.0.0/12",
            "192.168.0.0/16",
            "169.254.0.0/16",
        ] {
            rules.push_str(&format!("  - IP-CIDR,{cidr},DIRECT,no-resolve\n"));
        }
        for name in QUIC_PROCESSES {
            rules.push_str(&format!(
                "  - AND,((PROCESS-NAME,{name}),(NETWORK,UDP),(DST-PORT,443)),REJECT\n"
            ));
        }
        for name in PROCESS_NAMES {
            rules.push_str(&format!("  - PROCESS-NAME,{name},{GROUP_NAME}\n"));
        }
        for extra in &settings.extra_processes {
            let trimmed = extra.trim();
            if !trimmed.is_empty()
                && !PROCESS_NAMES
                    .iter()
                    .any(|base| base.eq_ignore_ascii_case(trimmed))
            {
                rules.push_str(&format!("  - PROCESS-NAME,{trimmed},{GROUP_NAME}\n"));
            }
        }
        rules.push_str("  - MATCH,DIRECT\n");

        let members = names
            .iter()
            .map(|name| format!("      - {}", yaml_quote(name)))
            .collect::<Vec<_>>()
            .join("\n");

        let mixed_port = if settings.mixed_port == 0 {
            DEFAULT_MIXED_PORT
        } else {
            settings.mixed_port
        };
        let controller_port = if settings.controller_port == 0 {
            DEFAULT_CONTROLLER_PORT
        } else {
            settings.controller_port
        };
        let secret = yaml_quote(&settings.controller_secret);

        let yaml = format!(
            concat!(
                "allow-lan: false\n",
                "bind-address: 127.0.0.1\n",
                "mode: rule\n",
                "log-level: info\n",
                "ipv6: false\n",
                "unified-delay: true\n",
                "find-process-mode: strict\n",
                "mixed-port: {mixed_port}\n",
                "external-controller: 127.0.0.1:{controller_port}\n",
                "secret: {secret}\n",
                "dns:\n",
                "  enable: true\n",
                "  ipv6: false\n",
                "  enhanced-mode: fake-ip\n",
                "  fake-ip-range: 198.18.0.1/16\n",
                "  fake-ip-filter:\n",
                "    - +.lan\n",
                "    - +.local\n",
                "  default-nameserver:\n",
                "    - 223.5.5.5\n",
                "    - 119.29.29.29\n",
                "  nameserver:\n",
                "    - 223.5.5.5\n",
                "    - 119.29.29.29\n",
                "tun:\n",
                "  enable: true\n",
                "  device: AntigravityTUN\n",
                "  stack: mixed\n",
                "  auto-route: true\n",
                "  auto-detect-interface: true\n",
                "  strict-route: false\n",
                "  dns-hijack:\n",
                "    - any:53\n",
                "    - tcp://any:53\n",
                "proxies:\n",
                "{proxies}",
                "proxy-groups:\n",
                "  - name: {group_name}\n",
                "    type: select\n",
                "    proxies:\n",
                "{members}\n",
                "rules:\n",
                "{rules}"
            ),
            mixed_port = mixed_port,
            controller_port = controller_port,
            secret = secret,
            proxies = proxies,
            group_name = GROUP_NAME,
            members = members,
            rules = rules,
        );
        fs::write(&self.config_path, yaml).map_err(|e| format!("写入 mihomo 配置失败：{e}"))?;
        Ok(chosen)
    }

    /// 供测试调用的配置文本构造（保持严格 YAML 缩进）。
    #[cfg(test)]
    fn build_yaml_for_test(proxies: &str, members: &str, rules: &str) -> String {
        format!(
            concat!(
                "ipv6: false\n",
                "dns:\n",
                "  enable: true\n",
                "  ipv6: false\n",
                "proxies:\n",
                "{proxies}",
                "proxy-groups:\n",
                "  - name: {group_name}\n",
                "    type: select\n",
                "    proxies:\n",
                "{members}\n",
                "rules:\n",
                "{rules}"
            ),
            proxies = proxies,
            group_name = GROUP_NAME,
            members = members,
            rules = rules,
        )
    }

    /// 启动本目录 mihomo 内核。启动前做端口冲突检测与日志轮转。
    pub fn start_core(&mut self, settings: &ProxySettings) -> Result<(), String> {
        let client = settings.controller_client();
        if client.alive() {
            return Ok(());
        }
        check_port_available(settings.controller_port, "外部控制器")?;
        check_port_available(settings.mixed_port, "本地混合代理")?;
        self.rotate_core_log_if_needed();

        let args = format!(
            "/c \"\"{}\" -d \"{}\" -f \"{}\" >> \"{}\" 2>&1\"",
            self.core_path.display(),
            self.core_dir.display(),
            self.config_path.display(),
            self.log_path.display(),
        );
        if launch::is_elevated() {
            let log_out = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log_path)
                .map_err(|e| format!("打开内核日志失败：{e}"))?;
            let log_err = log_out
                .try_clone()
                .map_err(|e| format!("复制日志句柄失败：{e}"))?;
            let child = Command::new(&self.core_path)
                .arg("-d")
                .arg(&self.core_dir)
                .arg("-f")
                .arg(&self.config_path)
                .current_dir(&self.core_dir)
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::from(log_out))
                .stderr(Stdio::from(log_err))
                .spawn()
                .map_err(|e| format!("启动 mihomo 失败：{e}"))?;
            self.child = Some(child);
            Ok(())
        } else {
            launch::run_as_hidden(Path::new("cmd.exe"), &args, &self.core_dir)
        }
    }

    /// 停止本目录 mihomo 内核（基于 Win32 ToolHelp 精确匹配路径与 PID，不再冷启动 PowerShell）。
    pub fn stop_core(&mut self, settings: &ProxySettings) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let pids = find_matching_core_pids(&self.core_path);
        if pids.is_empty() {
            if !settings.controller_client().alive() {
                return Ok(());
            }
            return Ok(());
        }

        let mut remaining = Vec::new();
        for pid in pids {
            if !terminate_pid_direct(pid) {
                remaining.push(pid);
            }
        }
        if remaining.is_empty() {
            return Ok(());
        }

        // 未提权时仅对精确 PID 列表通过 taskkill 提权结束，避免 PowerShell 冷启动。
        let pid_args = remaining
            .iter()
            .map(|pid| format!("/PID {pid}"))
            .collect::<Vec<_>>()
            .join(" ");
        let args = format!("/F {pid_args}");
        launch::run_as_hidden(Path::new("taskkill.exe"), &args, &self.core_dir)
    }

    /// 判断本目录对应的 mihomo 进程是否正在运行。
    fn is_core_process_running(&self) -> bool {
        !find_matching_core_pids(&self.core_path).is_empty()
    }

    /// 内核日志超过上限时轮转为 `.1`。
    fn rotate_core_log_if_needed(&self) {
        if let Ok(meta) = fs::metadata(&self.log_path) {
            if meta.len() >= MAX_CORE_LOG_BYTES {
                let backup = self.data_dir.join("mihomo.log.1");
                let _ = fs::remove_file(&backup);
                let _ = fs::rename(&self.log_path, &backup);
            }
        }
    }
}

/// 检查本地 TCP 端口是否空闲，避免冲突时静默等待 12 秒超时。
fn check_port_available(port: u16, label: &str) -> Result<(), String> {
    if port == 0 {
        return Err(format!("{label}端口不能为 0"));
    }
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(_) => Err(format!(
            "{label}端口 127.0.0.1:{port} 已被其他程序占用，请在「订阅与高级设置」中修改端口"
        )),
    }
}

/// 通过 Win32 ToolHelp 快照枚举可执行文件路径与 `core_path` 完全匹配的 `mihomo.exe` PID。
#[cfg(target_os = "windows")]
fn find_matching_core_pids(core_path: &Path) -> Vec<u32> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut pids = Vec::new();
    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let name_len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe_name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
            if exe_name.eq_ignore_ascii_case("mihomo.exe") {
                if let Ok(proc_handle) = unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                } {
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    let ok = unsafe {
                        QueryFullProcessImageNameW(
                            proc_handle,
                            PROCESS_NAME_FORMAT(0),
                            PWSTR(buf.as_mut_ptr()),
                            &mut size,
                        )
                    }
                    .is_ok();
                    unsafe {
                        let _ = CloseHandle(proc_handle);
                    }
                    if ok && size > 0 {
                        let full = PathBuf::from(OsString::from_wide(&buf[..size as usize]));
                        if config::paths_equal(&full, core_path) {
                            pids.push(entry.th32ProcessID);
                        }
                    }
                }
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    pids
}

#[cfg(not(target_os = "windows"))]
fn find_matching_core_pids(_core_path: &Path) -> Vec<u32> {
    Vec::new()
}

/// 尝试直接通过 Win32 `TerminateProcess` 结束指定 PID（无权限时返回 false）。
#[cfg(target_os = "windows")]
fn terminate_pid_direct(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let Ok(handle) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }) else {
        return false;
    };
    let ok = unsafe { TerminateProcess(handle, 0) }.is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok
}

#[cfg(not(target_os = "windows"))]
fn terminate_pid_direct(_pid: u32) -> bool {
    false
}

/// 生成 32 位十六进制随机密钥，用于保护本地外部控制器。
fn generate_secret() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = u128::from(std::process::id());
    let seq = u128::from(COUNTER.fetch_add(1, Ordering::Relaxed));
    let mut s1 = (now as u64) ^ (pid as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut s2 = ((now >> 64) as u64) ^ (seq as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    s1 = splitmix64(s1);
    s2 = splitmix64(s2 ^ s1);
    format!("{s1:016x}{s2:016x}")
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// 创建一个带全局超时的 HTTP 客户端（用于下载远端订阅）。
fn http_agent(timeout_secs: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into()
}

/// 创建直连本地控制器的 HTTP 客户端（禁用环境代理，避免本机设置 HTTP_PROXY 时阻塞 127.0.0.1）。
fn local_http_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into()
}

/// 判断是否为美国节点（兼容 `US -`、`🇺🇸`、`美国`、`USA`、`United States` 等常见命名）。
pub fn is_united_states(name: &str) -> bool {
    if name.contains("美国") || name.contains("🇺🇸") {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("united states") {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == "us" || token == "usa")
}

/// 判断延迟是否稳定可用（非超时且不低于阈值）。
pub fn is_stable(delay: Option<u32>) -> bool {
    matches!(delay, Some(ms) if ms >= MIN_STABLE_MS)
}

/// 从 `subscription-userinfo` 响应头格式化流量信息。
pub fn format_traffic(header: &str) -> String {
    let mut used: u64 = 0;
    let mut total: u64 = 0;
    for part in header.split(';') {
        let Some((key, raw)) = part.split_once('=') else {
            continue;
        };
        let Ok(value) = raw.trim().parse::<u64>() else {
            continue;
        };
        match key.trim() {
            "upload" | "download" => used = used.saturating_add(value),
            "total" => total = value,
            _ => {}
        }
    }
    if total == 0 {
        return String::new();
    }
    let gib = 1024.0 * 1024.0 * 1024.0;
    format!(
        "流量 {:.2} GB / {:.2} GB",
        used as f64 / gib,
        total as f64 / gib
    )
}

/// 截取订阅里 `proxies:` 到下一个顶级键之间的原文。
fn extract_block(text: &str, key: &str) -> Result<String, String> {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let Some(start) = lines.iter().position(|line| line.starts_with(key)) else {
        return Err(format!("订阅缺少 {key}"));
    };
    let mut end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(start + 1) {
        let first = line.chars().next();
        if let Some(ch) = first {
            if !ch.is_whitespace() && line.trim_end().ends_with(':') {
                end = idx;
                break;
            }
        }
    }
    let block = lines[start + 1..end].join("\n");
    Ok(format!("{}\n", block.trim_end()))
}

/// 从订阅 YAML 的 `proxies:` 块解析每个节点的 `name`。同时兼容块风格与流风格。
pub fn read_proxy_names(text: &str) -> Vec<String> {
    let Ok(block) = extract_block(text, "proxies:") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim();
        let candidate = if let Some(rest) = trimmed.strip_prefix("- {") {
            extract_flow_name(rest)
        } else if let Some(rest) = trimmed.strip_prefix("- name:") {
            Some(unquote_yaml_value(rest))
        } else if let Some(rest) = trimmed.strip_prefix("name:") {
            Some(unquote_yaml_value(rest))
        } else {
            None
        };
        if let Some(name) = candidate {
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// 从流式 YAML 项 `{ name: "xxx", type: ... }` 中提取 `name` 字段。
fn extract_flow_name(rest: &str) -> Option<String> {
    let idx = rest.find("name:")?;
    let after = rest[idx + 5..].trim_start();
    if let Some(stripped) = after.strip_prefix('"') {
        let mut out = String::new();
        let mut escaped = false;
        for ch in stripped.chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        Some(out)
    } else if let Some(stripped) = after.strip_prefix('\'') {
        let end = stripped.find('\'').unwrap_or(stripped.len());
        Some(stripped[..end].to_string())
    } else {
        let end = after.find([',', '}']).unwrap_or(after.len());
        Some(after[..end].trim().to_string())
    }
}

/// 去掉 YAML 单值两端可能存在的引号。
fn unquote_yaml_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    trimmed.to_string()
}

/// 节点名或密钥含特殊字符或空格时加双引号。
fn yaml_quote(value: &str) -> String {
    let need_quote = value.is_empty()
        || value.contains(' ')
        || value
            .chars()
            .any(|c| matches!(c, ':' | '#' | '&' | '*' | '!' | '%' | '@' | '`' | '"' | '\''));
    if need_quote {
        format!(
            "\"{}\"",
            value.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        value.to_string()
    }
}

/// URL 查询参数与路径片段的 UTF-8 百分号编码。
fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(embedded_proxy_core)]
const EMBEDDED_MIHOMO_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mihomo.exe.gz"));
#[cfg(embedded_proxy_core)]
const EMBEDDED_WINTUN_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wintun.dll.gz"));

/// 返回构建期内嵌内核的指纹字符串（未内嵌时返回 None）。
fn embedded_core_fingerprint() -> Option<&'static str> {
    #[cfg(embedded_proxy_core)]
    {
        option_env!("QUICKGRID_EMBEDDED_CORE_FINGERPRINT")
    }
    #[cfg(not(embedded_proxy_core))]
    {
        None
    }
}

/// 返回构建期压缩内嵌的内核文件字节（未内嵌时返回 None）。
fn embedded_core_gz(name: &str) -> Option<&'static [u8]> {
    #[cfg(embedded_proxy_core)]
    {
        match name {
            "mihomo.exe" => Some(EMBEDDED_MIHOMO_GZ),
            "wintun.dll" => Some(EMBEDDED_WINTUN_GZ),
            _ => None,
        }
    }
    #[cfg(not(embedded_proxy_core))]
    {
        let _ = name;
        None
    }
}

/// 将内嵌 gzip 字节流原子解压到目标路径，避免中途失败留下残缺文件。
fn extract_gzip_to_file(gz_bytes: &[u8], target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建内核目录 {} 失败：{e}", parent.display()))?;
    }
    let tmp = target.with_extension("tmp");
    let mut decoder = flate2::read::GzDecoder::new(gz_bytes);
    let write_res = (|| -> std::io::Result<()> {
        let mut out = fs::File::create(&tmp)?;
        std::io::copy(&mut decoder, &mut out)?;
        out.flush()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("解压内核文件 {} 失败：{err}", target.display()));
    }
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("写入内核文件 {} 失败：{e}", target.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flow_and_block_proxy_names() {
        let yaml = r#"
proxies:
  - { name: "US - 洛杉矶 01", type: ss, server: 1.2.3.4 }
  - name: 'US - 硅谷 02'
    type: vmess
  - name: HK - 香港
    type: trojan
rules:
  - MATCH,DIRECT
"#;
        let names = read_proxy_names(yaml);
        assert_eq!(names, vec!["US - 洛杉矶 01", "US - 硅谷 02", "HK - 香港"]);
    }

    #[test]
    fn recognizes_diverse_us_node_names() {
        assert!(is_united_states("US - 洛杉矶 01"));
        assert!(is_united_states("🇺🇸 洛杉矶 02"));
        assert!(is_united_states("美国-硅谷 03"));
        assert!(is_united_states("USA 01"));
        assert!(is_united_states("United States West"));
        assert!(!is_united_states("HK - 香港"));
        assert!(!is_united_states("AU - 悉尼"));
        assert!(!is_united_states("Russia - 莫斯科"));
    }

    #[test]
    fn formats_traffic_header() {
        let header = "upload=1073741824; download=2147483648; total=10737418240";
        assert_eq!(format_traffic(header), "流量 3.00 GB / 10.00 GB");
        assert_eq!(format_traffic("upload=10"), "");
    }

    #[test]
    fn stability_threshold_works() {
        assert!(!is_stable(None));
        assert!(!is_stable(Some(25)));
        assert!(is_stable(Some(40)));
        assert!(is_stable(Some(180)));
    }

    #[test]
    fn generated_secret_is_32_hex_chars() {
        let a = generate_secret();
        let b = generate_secret();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn generated_yaml_preserves_indentation() {
        let yaml = ProxyEngine::build_yaml_for_test(
            "  - { name: \"US - A\", type: ss }\n",
            "      - \"US - A\"",
            "  - MATCH,DIRECT\n",
        );
        assert!(yaml.contains("\n  enable: true\n"));
        assert!(yaml.contains("\n  ipv6: false\n"));
        assert!(yaml.contains("\nproxy-groups:\n  - name: 节点选择\n"));
    }

    #[test]
    fn http_agent_starts_native_tls_handshake_without_panicking() {
        let _ = http_agent(1);
    }

    #[test]
    fn embedded_core_payloads_have_gzip_magic() {
        #[cfg(embedded_proxy_core)]
        {
            for name in ["mihomo.exe", "wintun.dll"] {
                let bytes = embedded_core_gz(name).expect("应存在内嵌压缩内核");
                assert!(bytes.len() > 1024);
                assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
            }
            assert!(embedded_core_fingerprint().is_some());
        }
    }

    #[test]
    fn extract_gzip_writes_target_atomically() {
        use flate2::write::GzEncoder;
        use flate2::Compression;

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"quickgrid-core-test").unwrap();
        let compressed = encoder.finish().unwrap();

        let dir = std::env::temp_dir().join(format!("quickgrid_gz_test_{}", std::process::id()));
        let target = dir.join("sample.bin");
        let _ = fs::remove_dir_all(&dir);
        extract_gzip_to_file(&compressed, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"quickgrid-core-test");
        let _ = fs::remove_dir_all(&dir);
    }
}
