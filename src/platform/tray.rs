//! 在 eframe 的窗口线程处理通知区域消息，不创建额外消息循环。
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{Win32::UI::Shell::*, core::w};
pub static STOP: AtomicBool = AtomicBool::new(false);
const CALLBACK: u32 = WM_APP + 142;
thread_local! {
 static HIDE:Cell<bool>=const{Cell::new(false)};
 static INSTALLED:Cell<bool>=const{Cell::new(false)};
 static RESTART:Cell<u32>=const{Cell::new(0)};
}
fn notify(hwnd: HWND, action: NOTIFY_ICON_MESSAGE) -> bool {
    // 使用共享系统图标，无需 DestroyIcon。结构体和文本均在同步调用期有效。
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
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
pub fn install(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let h = HWND(win.hwnd.get() as *mut _);
    // 此处和销毁通知都在窗口所属线程，不向系统传递 Rust 对象指针。
    unsafe {
        RESTART.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        if SetWindowSubclass(h, Some(callback), 142, 0).as_bool() {
            INSTALLED.set(notify(h, NIM_ADD));
        }
    }
}
pub fn available() -> bool {
    INSTALLED.get()
}
pub fn minimize(enable: bool) {
    HIDE.set(enable)
}
fn restore(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
}
fn should_hide(command: usize) -> bool {
    (command as u32 & 0xfff0) == SC_MINIMIZE && HIDE.get() && available()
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
            dispatch(
                command,
                || restore(h),
                || {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
            );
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
        if msg == CALLBACK {
            match l.0 as u32 {
                WM_LBUTTONUP => restore(h),
                WM_RBUTTONUP => menu(h),
                _ => {}
            }
            return LRESULT(0);
        }
        if msg == WM_SYSCOMMAND && should_hide(w.0) {
            let _ = ShowWindow(h, SW_HIDE);
            return LRESULT(0);
        }
        if msg != 0 && msg == RESTART.get() {
            INSTALLED.set(notify(h, NIM_ADD));
            if !available() {
                restore(h)
            }
        }
        if msg == WM_NCDESTROY {
            notify(h, NIM_DELETE);
            let _ = RemoveWindowSubclass(h, Some(callback), id);
            INSTALLED.set(false);
        }
        DefSubclassProc(h, msg, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimize_only_when_restore_is_available() {
        let cmd = SC_MINIMIZE as usize;
        minimize(true);
        assert!(!should_hide(cmd));
        INSTALLED.set(true);
        assert!(should_hide(cmd | 1));
        assert!(!should_hide(SC_CLOSE as usize));
        minimize(false);
        assert!(!should_hide(cmd));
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
