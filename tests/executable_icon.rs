#![cfg(all(windows, target_env = "msvc"))]

use windows::{
    Win32::UI::{
        Shell::SHDefExtractIconW,
        WindowsAndMessaging::{DestroyIcon, HICON},
    },
    core::HSTRING,
};

#[test]
fn shell_extracts_pulse_icon_without_launching() {
    let file = HSTRING::from(env!("CARGO_BIN_EXE_pulse"));
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let mut icon = HICON::default();
        // Shell 直接从成品 EXE 的首个图标组提取。调用方拥有返回的 HICON。
        unsafe {
            let hr = SHDefExtractIconW(&file, 0, 0, Some(&mut icon), None, size);
            assert!(
                hr.is_ok() && !icon.is_invalid(),
                "提取 {size}px 图标失败 {hr:?}"
            );
            DestroyIcon(icon).unwrap();
        }
    }
}
