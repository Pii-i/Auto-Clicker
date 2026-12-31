//! 仅跟踪已配置的触发键和输出键，不保存输入历史。
use super::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

#[derive(Default)]
struct Edges {
    watched: HashSet<u32>,
    down: HashSet<u32>,
    triggers: HashMap<u32, (usize, bool)>,
    pending: Vec<Control>,
}
impl Edges {
    fn edge(&mut self, key: u32, down: bool) {
        if !self.watched.contains(&key) {
            return;
        }
        let changed = if down {
            self.down.insert(key)
        } else {
            self.down.remove(&key)
        };
        if changed && let Some(&(i, hold)) = self.triggers.get(&key) {
            if self.pending.len() >= 64 {
                self.pending.clear();
                self.pending.push(Control::Stop);
                return;
            }
            if down {
                self.pending.push(Control::Toggle(i))
            } else if hold {
                self.pending.push(Control::Release(i))
            }
        }
    }
}
thread_local! {static STATE:RefCell<Edges>=RefCell::default();}
fn edge(k: u32, down: bool) {
    STATE.with_borrow_mut(|s| s.edge(k, down))
}
pub fn vk(k: Key) -> u32 {
    match k {
        Key::Keyboard(v) => v.into(),
        Key::Left => 1,
        Key::Right => 2,
        Key::Middle => 4,
        Key::Side1 => 5,
        Key::Side2 => 6,
    }
}
pub fn physical(k: Key) -> bool {
    STATE.with_borrow(|s| s.down.contains(&vk(k)))
}
pub fn pressed(k: Key) -> bool {
    // 系统按键状态作为丢失松开事件时的额外停止条件。
    physical(k) && unsafe { GetAsyncKeyState(vk(k) as i32) < 0 }
}
pub fn drain() -> Vec<Control> {
    STATE.with_borrow_mut(|s| std::mem::take(&mut s.pending))
}
unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // 非负回调码时系统提供的结构仅在回调期间有效。
    unsafe {
        if code >= 0 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if !k.flags.contains(LLKHF_INJECTED) {
                let key = match k.vkCode {
                    160 | 161 => 16,
                    162 | 163 => 17,
                    164 | 165 => 18,
                    v => v,
                };
                edge(key, !k.flags.contains(LLKHF_UP))
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // 只检查按键消息，不读取位置。始终继续传递系统事件。
    unsafe {
        if code >= 0 {
            let m = &*(l.0 as *const MSLLHOOKSTRUCT);
            let msg = w.0 as u32;
            if m.flags & LLMHF_INJECTED == 0 {
                let key = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => 1,
                    WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => 4,
                    WM_XBUTTONDOWN | WM_XBUTTONUP => 4 + (m.mouseData >> 16),
                    _ => 0,
                };
                if key != 0 {
                    edge(
                        key,
                        matches!(
                            msg,
                            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                        ),
                    )
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
pub struct Hooks(Vec<HHOOK>);
impl Hooks {
    pub fn install(cfg: &Workspace, only: Option<usize>) -> Result<Self, String> {
        let mut state = Edges::default();
        for (i, t) in cfg.tasks.iter().enumerate() {
            if only.is_some_and(|j| j != i) {
                continue;
            }
            if t.while_held || matches!(t.toggle.key, Key::Side1 | Key::Side2) {
                let key = vk(t.toggle.key);
                state.triggers.insert(key, (i, t.while_held));
                state.watched.insert(key);
            }
            if t.actions.is_some() {
                let program = crate::sequence::Program::compile(cfg, t.id)?;
                state.watched.extend(program.keys.into_iter().map(vk));
            } else if t.plan.hold_ms > 0 {
                state.watched.insert(vk(t.plan.button));
            }
        }
        let mut hooks = Self(vec![]);
        let keyboard_needed = state.watched.iter().any(|k| *k > 6);
        let mouse_needed = state.watched.iter().any(|k| *k <= 6);
        STATE.with_borrow_mut(|s| *s = state);
        // 回调在安装线程的消息循环内运行，函数地址在进程生命周期内有效。
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            if keyboard_needed {
                hooks.0.push(
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(module.into()), 0)
                        .map_err(|e| e.to_string())?,
                )
            }
            if mouse_needed {
                hooks.0.push(
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(module.into()), 0)
                        .map_err(|e| e.to_string())?,
                )
            }
        }
        Ok(hooks)
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            unsafe {
                let _ = UnhookWindowsHookEx(h);
            }
        }
        STATE.with_borrow_mut(|s| *s = Edges::default());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_toggle_and_keyboard_hold_only_trigger_on_edges() {
        for key in [5, 6, 119] {
            for hold in [false, true] {
                let mut state = Edges::default();
                state.watched.insert(key);
                state.triggers.insert(key, (2, hold));
                for down in [true, true, false, false] {
                    state.edge(key, down);
                }
                assert!(state.down.is_empty());
                if hold {
                    assert!(matches!(
                        state.pending.as_slice(),
                        [Control::Toggle(2), Control::Release(2)]
                    ));
                } else {
                    assert!(matches!(state.pending.as_slice(), [Control::Toggle(2)]));
                }
            }
        }
    }
    #[test]
    fn filters_repeat_and_releases() {
        let mut s = Edges::default();
        s.triggers.insert(5, (1, true));
        s.watched.insert(5);
        for key in [65, 5, 5] {
            s.edge(key, true)
        }
        s.edge(5, false);
        s.edge(5, false);
        assert!(matches!(
            s.pending.as_slice(),
            [Control::Toggle(1), Control::Release(1)]
        ));
        assert!(s.down.is_empty());
    }
}
