//! 在 eframe 的窗口线程处理通知区域消息，不创建额外消息循环。
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{Win32::UI::Shell::*, core::w};
pub static STOP: AtomicBool = AtomicBool::new(false);
pub const TITLE: &str = "Pulse  ·  键鼠连点";
const CALLBACK: u32 = WM_APP + 142;
const CHECK_ICON: usize = 0x50554c53;
const ICON_ID: u32 = 1;
thread_local! {
 static ICON:Cell<HICON>=Cell::default();
 static HIDE:Cell<bool>=const{Cell::new(false)};
 static EXITING:Cell<bool>=const{Cell::new(false)};
 static INSTALLED:Cell<bool>=const{Cell::new(false)};
 static RESTART:Cell<u32>=const{Cell::new(0)};
}

// 主窗口和通知区共用高对比度的蓝底白色脉冲波形。
pub fn icon() -> eframe::egui::IconData {
    let mut rgba = vec![0; 32 * 32 * 4];
    let points = [
        (3, 16),
        (8, 16),
        (12, 7),
        (18, 25),
        (22, 13),
        (25, 16),
        (28, 16),
    ];
    for y in 0..32_i32 {
        for x in 0..32_i32 {
            let dx = x - x.clamp(6, 25);
            let dy = y - y.clamp(6, 25);
            if dx * dx + dy * dy > 36 {
                continue;
            }
            let line = points.windows(2).any(|p| {
                let (u, v) = (x - p[0].0, y - p[0].1);
                let (a, b) = (p[1].0 - p[0].0, p[1].1 - p[0].1);
                let t = ((a * u + b * v) as f32 / (a * a + b * b) as f32).clamp(0., 1.);
                (u as f32 - t * a as f32).powi(2) + (v as f32 - t * b as f32).powi(2) <= 3.25
            });
            let offset = ((y * 32 + x) * 4) as usize;
            rgba[offset..offset + 4].copy_from_slice(if line {
                &[255, 255, 255, 255]
            } else {
                &[26, 105, 235, 255]
            });
        }
    }
    eframe::egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

fn create_icon() -> windows::core::Result<HICON> {
    let mut bgra = icon().rgba;
    let mut mask = [0u8; 32 * 4];
    for (i, p) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.swap(0, 2);
        if p[3] == 0 {
            mask[i / 8] |= 0x80 >> (i % 8);
        }
    }
    // 32×32，单色 AND 掩码每行 4 字节，BGRA 每行 128 字节。
    unsafe { CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), bgra.as_ptr()) }
}

/// 只唤回同一路径的隐藏实例，避免在找不到托盘图标时重复启动任务。
pub fn restore_existing() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let title = windows::core::HSTRING::from(TITLE);
    let mut after = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, PCWSTR::null(), &title) {
            after = Some(h);
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if IsWindowVisible(h).as_bool()
                || pid == std::process::id()
                || !super::targets::image(pid)
                    .is_some_and(|p| p.eq_ignore_ascii_case(&exe.to_string_lossy()))
            {
                continue;
            }
            let _ = AllowSetForegroundWindow(pid);
            SendMessageTimeoutW(
                h,
                CALLBACK,
                WPARAM(ICON_ID as usize),
                LPARAM(WM_LBUTTONUP as isize),
                SMTO_ABORTIFHUNG,
                1500,
                None,
            );
            if IsWindowVisible(h).as_bool() {
                return true;
            }
        }
    }
    false
}
fn notify(hwnd: HWND, action: NOTIFY_ICON_MESSAGE) -> bool {
    // 图标句柄由窗口持有，销毁前先从通知区移除。
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_STATE,
            dwStateMask: NIS_HIDDEN,
            uCallbackMessage: CALLBACK,
            hIcon: ICON.get(),
            ..Default::default()
        };
        for (dst, c) in data
            .szTip
            .iter_mut()
            .zip("Pulse · 左键显示，右键菜单".encode_utf16())
        {
            *dst = c
        }
        Shell_NotifyIconW(action, &data).as_bool()
    }
}
fn registered(h: HWND) -> bool {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: h,
        uID: ICON_ID,
        ..Default::default()
    };
    unsafe { Shell_NotifyIconGetRect(&id).is_ok() }
}
fn refresh_icon(h: HWND) -> bool {
    let ok = !ICON.get().is_invalid() && (notify(h, NIM_MODIFY) || notify(h, NIM_ADD));
    INSTALLED.set(ok);
    ok
}
pub fn install(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let h = HWND(win.hwnd.get() as *mut _);
    install_window(h);
}
fn install_window(h: HWND) {
    // 此处和销毁通知都在窗口所属线程，不向系统传递 Rust 对象指针。
    unsafe {
        RESTART.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        if SetWindowSubclass(h, Some(callback), 142, 0).as_bool() {
            ICON.set(create_icon().unwrap_or_default());
            refresh_icon(h);
        }
    }
}
pub fn available() -> bool {
    INSTALLED.get()
}
pub fn hide_on_close(enable: bool) {
    HIDE.set(enable)
}
fn restore(h: HWND) {
    unsafe {
        let _ = KillTimer(Some(h), CHECK_ICON);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
}
fn should_hide(msg: u32, command: usize) -> bool {
    (msg == WM_CLOSE || (msg == WM_SYSCOMMAND && (command as u32 & 0xfff0) == SC_CLOSE))
        && HIDE.get()
        && available()
        && !EXITING.get()
}

fn dispatch(command: i32, show: impl FnOnce(), close: impl FnOnce()) {
    if matches!(command, 2 | 3) {
        STOP.store(true, Ordering::Release);
    }
    if matches!(command, 1 | 3) {
        show();
    }
    if command == 3 {
        close();
    }
}
fn request_exit(h: HWND) {
    // 显式退出必须绕过关闭到托盘，等 eframe 正常清理工作线程和配置。
    EXITING.set(unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok());
}
fn menu(h: HWND) {
    // 菜单只在回调内使用，关闭后立即释放。
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("显示 Pulse"));
        let _ = AppendMenuW(m, MF_STRING, 2, w!("全部停止"));
        let _ = AppendMenuW(m, MF_STRING, 3, w!("退出 Pulse"));
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() {
            let _ = SetForegroundWindow(h);
            let command =
                TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None).0;
            dispatch(command, || restore(h), || request_exit(h));
        }
        let _ = DestroyMenu(m);
    }
}
unsafe extern "system" fn callback(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // Windows 子类回调，未消费的窗口消息全部转发给 eframe。
    unsafe {
        if super::capture::message(msg, w, l) {
            return LRESULT(1);
        }
        if msg == CALLBACK && w.0 == ICON_ID as usize {
            match l.0 as u32 {
                WM_LBUTTONUP => restore(h),
                WM_RBUTTONUP => menu(h),
                _ => {}
            }
            return LRESULT(0);
        }
        if should_hide(msg, w.0) {
            if refresh_icon(h) && SetTimer(Some(h), CHECK_ICON, 3000, None) != 0 {
                let _ = ShowWindow(h, SW_HIDE);
            } else {
                let _ = ShowWindow(h, SW_MINIMIZE);
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && w.0 == CHECK_ICON {
            if !IsWindowVisible(h).as_bool() && !registered(h) && !refresh_icon(h) {
                restore(h);
            }
            return LRESULT(0);
        }
        if msg != 0 && msg == RESTART.get() && !refresh_icon(h) && !IsWindowVisible(h).as_bool() {
            restore(h)
        }
        if msg == WM_NCDESTROY {
            let _ = KillTimer(Some(h), CHECK_ICON);
            notify(h, NIM_DELETE);
            let icon = ICON.take();
            if !icon.is_invalid() {
                let _ = DestroyIcon(icon);
            }
            let _ = RemoveWindowSubclass(h, Some(callback), id);
            INSTALLED.set(false);
            EXITING.set(false);
            HIDE.set(false);
        }
        DefSubclassProc(h, msg, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要交互式 Windows 桌面及系统托盘"]
    fn native_window_lifecycle() {
        // 使用独立窗口验证真正的窗口消息，不向其他程序发送输入。
        unsafe {
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Pulse 托盘测试"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                280,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            install_window(h);
            assert!(available());
            hide_on_close(true);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            SendMessageW(
                h,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MINIMIZE as usize)),
                Some(LPARAM(0)),
            );
            assert!(IsWindowVisible(h).as_bool() && IsIconic(h).as_bool());
            let _ = ShowWindow(h, SW_RESTORE);
            SendMessageW(
                h,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_CLOSE as usize)),
                Some(LPARAM(0)),
            );
            assert!(IsWindow(Some(h)).as_bool() && !IsWindowVisible(h).as_bool());
            assert!(registered(h));
            // 主动移除测试图标，验证隐藏窗口自己的定时器可在无重绘时补回。
            assert!(notify(h, NIM_DELETE));
            assert!(!registered(h));
            let mut timer = MSG::default();
            let start = std::time::Instant::now();
            while !registered(h) && start.elapsed() < Duration::from_secs(6) {
                if PeekMessageW(&mut timer, Some(h), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
                    DispatchMessageW(&timer);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(registered(h) && !IsWindowVisible(h).as_bool());
            assert!(notify(h, NIM_DELETE));
            SendMessageW(h, RESTART.get(), None, None);
            assert!(registered(h));
            SendMessageW(
                h,
                CALLBACK,
                Some(WPARAM(1)),
                Some(LPARAM(WM_LBUTTONUP as isize)),
            );
            assert!(IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool());
            SendMessageW(h, WM_CLOSE, None, None);
            assert!(!IsWindowVisible(h).as_bool());
            request_exit(h);
            let mut msg = MSG::default();
            assert!(PeekMessageW(&mut msg, Some(h), WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool());
            DispatchMessageW(&msg);
            assert!(!IsWindow(Some(h)).as_bool() && !available());
            assert!(!registered(h));
            assert!(ICON.get().is_invalid());
        }
    }

    #[test]
    fn close_hides_only_when_recoverable_and_not_exiting() {
        hide_on_close(true);
        assert!(!should_hide(WM_CLOSE, 0));
        INSTALLED.set(true);
        assert!(should_hide(WM_CLOSE, 0));
        assert!(should_hide(WM_SYSCOMMAND, SC_CLOSE as usize | 1));
        assert!(!should_hide(WM_SYSCOMMAND, SC_MINIMIZE as usize));
        assert!(!should_hide(WM_QUERYENDSESSION, 0));
        EXITING.set(true);
        assert!(!should_hide(WM_CLOSE, 0));
        EXITING.set(false);
        hide_on_close(false);
        assert!(!should_hide(WM_CLOSE, 0));
        assert!(!should_hide(WM_SYSCOMMAND, SC_MINIMIZE as usize));
        INSTALLED.set(false);
    }

    #[test]
    fn menu_show_stop_and_exit() {
        for (cmd, expected) in [
            (0, (false, false, false)),
            (1, (true, false, false)),
            (2, (false, true, false)),
            (3, (true, true, true)),
        ] {
            let mut shown = false;
            let mut closed = false;
            dispatch(
                cmd,
                || shown = true,
                || {
                    assert!(STOP.load(Ordering::Acquire));
                    closed = true;
                },
            );
            assert_eq!(
                (shown, STOP.swap(false, Ordering::AcqRel), closed),
                expected
            );
        }
    }
}
