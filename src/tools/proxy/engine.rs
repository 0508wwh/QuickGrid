//! Gemini / Antigravity 代理核心引擎：订阅管理、mihomo 配置生成、内核启停与外部控制器。

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::config;
use crate::core::launch;

/// 代理策略组名称。
pub const GROUP_NAME: &str = "节点选择";
/// 美国节点前缀。
pub const US_PREFIX: &str = "US -";
/// 低于此延迟视为未真正出网，不参与“优选最快”。
pub const MIN_STABLE_MS: u32 = 40;
/// mihomo 外部控制器地址。
const CONTROLLER: &str = "http://127.0.0.1:19090";
/// 本地混合代理端口。
const MIXED_PORT: u16 = 17890;
/// 延迟测速目标。
const TEST_URL: &str = "https://www.gstatic.com/generate_204";
/// 单节点测速超时（毫秒）。
const TEST_TIMEOUT_MS: u32 = 5000;
/// 无窗口子进程标志。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 只代理这些进程，其余流量走 DIRECT。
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

/// 代理配置（兼容原 C# 工具的 `settings.json` 结构）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProxySettings {
    /// 订阅地址。不硬编码在源码中，由用户配置或从旧目录迁移。
    #[serde(default)]
    pub subscription: String,
    /// 上次选中的节点名。
    #[serde(default)]
    pub node: String,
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

    /// 确保内核文件 `mihomo.exe` 和 `wintun.dll` 就绪。
    /// 优先复用已存在文件，其次从程序同目录 `data\core` 复制，最后自动解压构建期内嵌内核。
    pub fn ensure_core(&self) -> Result<(), String> {
        let _ = fs::create_dir_all(&self.core_dir);
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("data").join("core"));
            }
        }

        for name in ["mihomo.exe", "wintun.dll"] {
            let target = self.core_dir.join(name);
            if target.is_file() && fs::metadata(&target).is_ok_and(|m| m.len() > 0) {
                continue;
            }
            if let Some(source) = roots.iter().map(|r| r.join(name)).find(|p| p.is_file()) {
                fs::copy(&source, &target)
                    .map_err(|e| format!("复制内核文件 {name} 失败：{e}"))?;
                continue;
            }
            if let Some(gz_bytes) = embedded_core_gz(name) {
                extract_gzip_to_file(gz_bytes, &target)?;
                continue;
            }
            return Err(format!(
                "找不到内核文件：{name}（请确认已放入 {}）",
                self.core_dir.display()
            ));
        }
        Ok(())
    }

    /// 读取设置文件。文件不存在或损坏时返回默认值。
    pub fn load_settings(&self) -> ProxySettings {
        let Ok(text) = fs::read_to_string(&self.settings_path) else {
            return ProxySettings::default();
        };
        serde_json::from_str::<ProxySettings>(&text).unwrap_or_default()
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
    pub fn write_config(&self, selected: &str) -> Result<String, String> {
        let text =
            fs::read_to_string(&self.cache_path).map_err(|e| format!("读取订阅缓存失败：{e}"))?;
        let names = read_proxy_names(&text);
        if names.is_empty() {
            return Err("订阅里没有可用节点".to_string());
        }
        let chosen = if is_united_states(selected) && names.iter().any(|n| n == selected) {
            selected.to_string()
        } else {
            names
                .iter()
                .find(|n| is_united_states(n))
                .cloned()
                .unwrap_or_else(|| names[0].clone())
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
        rules.push_str("  - MATCH,DIRECT\n");

        let members = names
            .iter()
            .map(|name| format!("      - {}", yaml_quote(name)))
            .collect::<Vec<_>>()
            .join("\n");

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
                "external-controller: 127.0.0.1:19090\n",
                "secret: \"\"\n",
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
            mixed_port = MIXED_PORT,
            proxies = proxies,
            group_name = GROUP_NAME,
            members = members,
            rules = rules,
        );
        fs::write(&self.config_path, yaml).map_err(|e| format!("写入 mihomo 配置失败：{e}"))?;
        Ok(chosen)
    }

    /// 供测试与诊断调用的配置文本构造（保持严格 YAML 缩进）。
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

    /// 启动本目录 mihomo 内核。当前进程无管理员权限时按需通过 UAC 提权启动。
    pub fn start_core(&mut self) -> Result<(), String> {
        if self.controller_alive() {
            return Ok(());
        }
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

    /// 停止本目录 mihomo 内核。不会误关其他目录的代理内核。
    pub fn stop_core(&mut self) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !self.controller_alive() {
            return Ok(());
        }
        let core_str = self.core_path.display().to_string().replace('\'', "''");
        let ps_cmd = format!(
            "-NoProfile -WindowStyle Hidden -Command \"Get-CimInstance Win32_Process -Filter \\\"Name='mihomo.exe'\\\" | Where-Object {{ $_.ExecutablePath -eq '{core_str}' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}\""
        );
        if launch::is_elevated() {
            let _ = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &format!(
                        "Get-CimInstance Win32_Process -Filter \"Name='mihomo.exe'\" | Where-Object {{ $_.ExecutablePath -eq '{core_str}' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}"
                    ),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            Ok(())
        } else {
            launch::run_as_hidden(Path::new("powershell.exe"), &ps_cmd, &self.core_dir)
        }
    }

    /// 检查外部控制器是否在线。
    pub fn controller_alive(&self) -> bool {
        let agent = local_http_agent(1);
        agent
            .get(&format!("{CONTROLLER}/version"))
            .call()
            .is_ok()
    }

    /// 等待外部控制器就绪。
    pub fn wait_ready(&self, seconds: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < deadline {
            if self.controller_alive() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    }

    /// 切换策略组当前节点。
    pub fn select_node(&self, name: &str) -> Result<(), String> {
        let body = json!({ "name": name }).to_string();
        let url = format!("{CONTROLLER}/proxies/{}", encode_uri_component(GROUP_NAME));
        local_http_agent(5)
            .put(&url)
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("切换节点失败：{e}"))?;
        Ok(())
    }

    /// 读取策略组当前节点名。
    pub fn current_node(&self) -> Result<String, String> {
        let url = format!("{CONTROLLER}/proxies/{}", encode_uri_component(GROUP_NAME));
        let mut resp = local_http_agent(5)
            .get(&url)
            .call()
            .map_err(|e| format!("读取当前节点失败：{e}"))?;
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
            "{CONTROLLER}/proxies/{}/delay?url={}&timeout={TEST_TIMEOUT_MS}",
            encode_uri_component(name),
            encode_uri_component(TEST_URL)
        );
        let mut resp = local_http_agent(8).get(&url).call().ok()?;
        let text = resp.body_mut().read_to_string().ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let ms = value.get("delay")?.as_u64()? as u32;
        if ms > 0 { Some(ms) } else { None }
    }

    /// 让正在运行的内核重新加载配置文件。
    pub fn reload_config(&self) -> Result<(), String> {
        let body = json!({ "path": self.config_path.display().to_string() }).to_string();
        let url = format!("{CONTROLLER}/configs?force=true");
        local_http_agent(10)
            .put(&url)
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("重载配置失败：{e}"))?;
        Ok(())
    }

    /// 追加一行带时间戳的本地日志到文件（便于排查）。
    #[allow(dead_code)]
    pub fn append_log_line(&self, line: &str) {
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.log_path) {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// 创建一个带全局超时的 HTTP 客户端（用于下载远端订阅）。
/// `ureq` 3.x 默认尝试 `Rustls`，但本项目仅启用 `native-tls`，必须显式指定 `TlsProvider::NativeTls`，
/// 否则访问 `https://` 订阅地址时后台线程会直接 panic。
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

/// 判断是否为美国节点。
pub fn is_united_states(name: &str) -> bool {
    name.starts_with(US_PREFIX)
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

/// 节点名含特殊字符或空格时加双引号。
fn yaml_quote(value: &str) -> String {
    let need_quote = value.contains(' ')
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

/// 确保未直接用到但保留以备诊断读取的映射类型不会报错。
#[allow(dead_code)]
fn _unused_map_guard(_: &HashMap<String, String>) {}

#[cfg(embedded_proxy_core)]
const EMBEDDED_MIHOMO_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mihomo.exe.gz"));
#[cfg(embedded_proxy_core)]
const EMBEDDED_WINTUN_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wintun.dll.gz"));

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
    fn generated_yaml_preserves_indentation() {
        let yaml = ProxyEngine::build_yaml_for_test(
            "  - { name: \"US - A\", type: ss }\n",
            "      - \"US - A\"",
            "  - MATCH,DIRECT\n",
        );
        assert!(yaml.contains("\n  enable: true\n"));
        assert!(yaml.contains("\n  ipv6: false\n"));
        assert!(yaml.contains("\n    proxies:\n      - \"US - A\"\n"));
    }

    #[test]
    fn extract_gzip_writes_target_atomically() {
        use flate2::write::GzEncoder;
        use flate2::Compression;

        let payload = b"quickgrid-core-payload-test-data";
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        let gz = encoder.finish().unwrap();

        let dir = std::env::temp_dir().join(format!("quickgrid_test_{}", std::process::id()));
        let target = dir.join("mihomo.exe");
        extract_gzip_to_file(&gz, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), payload);
        assert!(!target.with_extension("tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(embedded_proxy_core)]
    #[test]
    fn embedded_core_payloads_have_gzip_magic() {
        for name in ["mihomo.exe", "wintun.dll"] {
            let bytes = embedded_core_gz(name).expect("应包含内嵌内核字节");
            assert!(bytes.len() > 100 && bytes[0] == 0x1f && bytes[1] == 0x8b);
        }
    }

    #[test]
    fn http_agent_starts_native_tls_handshake_without_panicking() {
        use std::io::Read;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut header = [0u8; 3];
            stream.read_exact(&mut header).unwrap();
            // TLS 握手记录类型为 22，主版本号为 3。
            assert_eq!(&header[..2], &[22, 3]);
        });

        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .new_agent();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            agent.get(format!("https://{addr}/")).call()
        }));
        assert!(result.is_ok(), "HTTPS 请求不应 panic");
        assert!(result.unwrap().is_err());
        server.join().unwrap();
    }
}
