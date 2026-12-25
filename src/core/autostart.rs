//! Windows 开机自启动管理（读写当前用户 Run 注册表项，默认静默驻留托盘）。

use std::path::{Path, PathBuf};

/// 开机自启动时附加的静默启动参数，启动后直接隐藏到系统托盘。
pub const SILENT_ARG: &str = "--silent";

/// 开机自启动状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutostartState {
    /// 未开启。
    Disabled,
    /// 已开启且指向当前可执行文件。
    Enabled,
    /// 已开启但注册表中记录的路径与当前可执行文件不一致（程序被移动过）。
    StalePath(String),
}

impl AutostartState {
    /// 是否处于开启状态（包含路径漂移状态）。
    pub fn is_enabled(&self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

/// 当前用户开机自启动注册表路径。
#[cfg(target_os = "windows")]
const RUN_SUBKEY: windows::core::PCWSTR =
    windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// 注册表值名称。
#[cfg(target_os = "windows")]
const VALUE_NAME: windows::core::PCWSTR = windows::core::w!("QuickGrid");

/// 判断当前进程是否以静默模式启动。
pub fn is_silent_launch() -> bool {
    has_silent_arg(std::env::args().skip(1))
}

/// 检查参数列表中是否包含静默启动标识。
fn has_silent_arg<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == SILENT_ARG)
}

/// 生成写入注册表的启动命令行（路径加双引号以兼容空格，并附带静默参数）。
fn build_command_line(exe_path: &Path) -> String {
    format!("\"{}\" {SILENT_ARG}", exe_path.display())
}

/// 从注册表命令行字符串中提取可执行文件路径。
fn extract_exe_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let path = rest[..end].trim();
        if path.is_empty() {
            None
        } else {
            Some(PathBuf::from(path))
        }
    } else {
        let path = trimmed.split_whitespace().next()?;
        Some(PathBuf::from(path))
    }
}

/// 读取当前注册表中记录的开机自启动命令行。
#[cfg(target_os = "windows")]
fn read_registered_command() -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let mut size: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size <= 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(not(target_os = "windows"))]
fn read_registered_command() -> Option<String> {
    None
}

/// 查询当前开机自启动详细状态（包含路径漂移检测）。
pub fn status() -> AutostartState {
    let Some(cmd) = read_registered_command() else {
        return AutostartState::Disabled;
    };
    let Ok(current_exe) = std::env::current_exe() else {
        return AutostartState::Enabled;
    };
    match extract_exe_from_command(&cmd) {
        Some(registered) if crate::core::config::paths_equal(&registered, &current_exe) => {
            AutostartState::Enabled
        }
        Some(registered) => AutostartState::StalePath(registered.display().to_string()),
        None => AutostartState::StalePath(cmd),
    }
}

/// 查询当前是否已开启开机自启动。
#[allow(dead_code)]
pub fn is_enabled() -> bool {
    status().is_enabled()
}

/// 开启或关闭当前用户的 Windows 开机自启动。
#[cfg(target_os = "windows")]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    if enabled {
        let exe = std::env::current_exe()
            .map_err(|err| format!("无法获取当前程序路径：{err}"))?;
        let cmd = build_command_line(&exe);
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2)
        };

        let mut key = HKEY::default();
        let open_status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if open_status.is_err() {
            return Err(format!("无法打开自启动注册表项（错误码 {}）", open_status.0));
        }
        let set_status = unsafe { RegSetValueExW(key, VALUE_NAME, None, REG_SZ, Some(bytes)) };
        let _ = unsafe { RegCloseKey(key) };
        if set_status.is_err() {
            return Err(format!("写入开机自启动失败（错误码 {}）", set_status.0));
        }
        Ok(())
    } else {
        let mut key = HKEY::default();
        let open_status = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, None, KEY_SET_VALUE, &mut key)
        };
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_status.is_err() {
            return Err(format!("无法打开自启动注册表项（错误码 {}）", open_status.0));
        }
        let del_status = unsafe { RegDeleteValueW(key, VALUE_NAME) };
        let _ = unsafe { RegCloseKey(key) };
        if del_status.is_ok() || del_status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("移除开机自启动失败（错误码 {}）", del_status.0))
        }
    }
}

/// 非 Windows 平台占位实现。
#[cfg(not(target_os = "windows"))]
pub fn set_enabled(_enabled: bool) -> Result<(), String> {
    Err("当前系统不支持开机自启动设置".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn command_line_quotes_path_and_appends_silent_arg() {
        let exe = PathBuf::from(r"C:\Program Files\QuickGrid\QuickGrid.exe");
        assert_eq!(
            build_command_line(&exe),
            r#""C:\Program Files\QuickGrid\QuickGrid.exe" --silent"#
        );
    }

    #[test]
    fn extracts_exe_path_from_quoted_and_unquoted_commands() {
        assert_eq!(
            extract_exe_from_command(r#""C:\Program Files\QuickGrid\QuickGrid.exe" --silent"#),
            Some(PathBuf::from(r"C:\Program Files\QuickGrid\QuickGrid.exe"))
        );
        assert_eq!(
            extract_exe_from_command(r"C:\Tools\QuickGrid.exe --silent"),
            Some(PathBuf::from(r"C:\Tools\QuickGrid.exe"))
        );
        assert_eq!(extract_exe_from_command("   "), None);
    }

    #[test]
    fn detects_silent_launch_argument() {
        assert!(has_silent_arg(["--silent"]));
        assert!(has_silent_arg(["--other", "--silent"]));
        assert!(!has_silent_arg(["--verbose"]));
        assert!(!has_silent_arg(Vec::<&str>::new()));
    }
}
