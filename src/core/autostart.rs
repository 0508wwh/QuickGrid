//! Windows 开机自启动管理（读写当前用户 Run 注册表项，默认静默驻留托盘）。

use std::path::Path;

/// 开机自启动时附加的静默启动参数，启动后直接隐藏到系统托盘。
pub const SILENT_ARG: &str = "--silent";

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

/// 查询当前是否已开启开机自启动。
#[cfg(target_os = "windows")]
pub fn is_enabled() -> bool {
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
    status.is_ok() && size > 2
}

/// 非 Windows 平台占位实现。
#[cfg(not(target_os = "windows"))]
pub fn is_enabled() -> bool {
    false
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
    fn detects_silent_launch_argument() {
        assert!(has_silent_arg(["--silent"]));
        assert!(has_silent_arg(["--other", "--silent"]));
        assert!(!has_silent_arg(["--verbose"]));
        assert!(!has_silent_arg(Vec::<&str>::new()));
    }
}
