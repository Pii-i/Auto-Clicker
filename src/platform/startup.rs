//! 以当前用户的登录启动项为准，工作区的导入和恢复不会更改此选项。
use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{Foundation::*, System::Registry::*},
    core::{PCWSTR, w},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Pulse.AutoClicker");

fn command(path: &Path) -> io::Result<Vec<u16>> {
    let cmd: Vec<_> = std::iter::once(34)
        .chain(path.as_os_str().encode_wide())
        .chain([34, 0])
        .collect();
    if cmd.len() > 260 {
        return Err(io::Error::other("启动路径太长，请将 Pulse 移到较短的路径"));
    }
    Ok(cmd)
}

fn read(key: PCWSTR, name: PCWSTR) -> io::Result<Option<Vec<u16>>> {
    let mut buf = vec![0u16; 261];
    let mut bytes = (buf.len() * 2) as u32;
    // 只读取专用的字符串值，返回长度包含终止符。
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    code.ok()?;
    buf.truncate(bytes as usize / 2);
    Ok(Some(buf))
}

fn update(key: PCWSTR, name: PCWSTR, enabled: bool) -> io::Result<bool> {
    if enabled {
        let cmd = command(&std::env::current_exe()?)?;
        // 系统同步复制包括双引号和结束符的 UTF-16 命令行。
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ.0,
                Some(cmd.as_ptr().cast()),
                (cmd.len() * 2) as u32,
            )
        }
        .ok()?;
    } else {
        let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) };
        if !matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            code.ok()?;
        }
    }
    let actual = read(key, name)?.is_some();
    if actual != enabled {
        return Err(io::Error::other("无法确认启动项状态"));
    }
    Ok(actual)
}

pub fn enabled() -> io::Result<bool> {
    Ok(read(RUN, NAME)?.is_some())
}
pub fn set(enabled: bool) -> io::Result<bool> {
    update(RUN, NAME, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_unicode_path() {
        let cmd = command(Path::new(r"D:\我的 工具\pulse.exe")).unwrap();
        assert_eq!(
            String::from_utf16(&cmd).unwrap(),
            "\"D:\\我的 工具\\pulse.exe\"\0"
        );
        assert!(command(Path::new(&"x".repeat(260))).is_err());
    }
    #[test]
    #[ignore = "使用当前用户的非启动注册表位置验证读写，需交互会话"]
    fn registry_roundtrip() {
        let key = w!("Software");
        let value = windows::core::HSTRING::from(format!("Pulse.Test.{}", std::process::id()));
        let name = PCWSTR(value.as_ptr());
        assert_eq!(read(key, name).unwrap(), None);
        assert!(update(key, name, true).unwrap());
        let actual = read(key, name).unwrap();
        assert!(!update(key, name, false).unwrap());
        assert!(!update(key, name, false).unwrap());
        assert_eq!(
            actual,
            Some(command(&std::env::current_exe().unwrap()).unwrap())
        );
    }
}
