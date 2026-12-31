//! 只在用户点击录入后处理 Pulse 当前窗口的按键消息。
use super::*;
use pulse::domain::Hotkey;
use std::cell::Cell;
thread_local! {
 static LISTEN:Cell<bool>=const{Cell::new(false)};
 static RESULT:Cell<Option<Result<Hotkey,&'static str>>>=const{Cell::new(None)};
}
pub fn start() {
    RESULT.set(None);
    LISTEN.set(true);
}
pub fn cancel() {
    LISTEN.set(false);
    RESULT.set(None)
}
pub fn take() -> Option<Result<Hotkey, &'static str>> {
    RESULT.take()
}
pub fn message(msg: u32, w: WPARAM, l: LPARAM) -> bool {
    if !LISTEN.get() {
        return false;
    }
    let key = match msg {
        WM_KILLFOCUS => {
            LISTEN.set(false);
            RESULT.set(Some(Err("已取消录入")));
            return false;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if l.0 & (1 << 30) != 0 || matches!(w.0, 16..=18 | 91 | 92) {
                return false;
            }
            Key::Keyboard(w.0 as u8)
        }
        WM_XBUTTONDOWN => {
            if w.0 >> 16 == 1 {
                Key::Side1
            } else {
                Key::Side2
            }
        }
        _ => return false,
    };
    // GetKeyState 对应当前窗口正在处理的按键消息。
    let modifiers = [
        (VK_CONTROL, Modifier::Ctrl),
        (VK_MENU, Modifier::Alt),
        (VK_SHIFT, Modifier::Shift),
        (VK_LWIN, Modifier::Win),
        (VK_RWIN, Modifier::Win),
    ]
    .into_iter()
    .filter_map(|(v, m)| (unsafe { GetKeyState(v.0.into()) } < 0).then_some(m))
    .collect();
    let result = match key {
        Key::Keyboard(27) => Err("已取消录入"),
        Key::Keyboard(48..=57 | 65..=90 | 96..=105 | 112..=122) | Key::Side1 | Key::Side2 => {
            Ok(Hotkey { key, modifiers })
        }
        _ => Err("请选择字母、数字、F1 至 F11 或鼠标侧键"),
    };
    RESULT.set(Some(result));
    LISTEN.set(false);
    true
}
