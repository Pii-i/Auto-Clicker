//! Win32 调用仅在所属线程执行，原生句柄不传到 UI。
use pulse::{
    domain::Key,
    input::{Event, InputBackend, SendError},
};
use std::time::Duration;
use windows::{
    Win32::{
        Foundation::*,
        System::Console::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::PCWSTR,
};

pub fn detach_console() {
    let mut ids = [0; 2];
    // 只关闭资源管理器为当前进程单独创建的控制台。
    unsafe {
        if GetConsoleProcessList(&mut ids) == 1 {
            let _ = FreeConsole();
        }
    }
}
pub fn alert(message: &str) {
    let s: Vec<_> = message.encode_utf16().chain([0]).collect();
    // 字符串在同步弹窗返回前一直有效。
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(s.as_ptr()),
            windows::core::w!("Pulse"),
            MB_ICONERROR,
        );
    }
}
use crate::workspace::{Workspace, hotkey};
pub mod capture;
pub mod hooks;
pub mod startup;
pub mod targets;
pub mod timer;
pub mod tray;
use pulse::domain::Modifier;
pub enum Control {
    Stop,
    Pause,
    Toggle(usize),
    Release(usize),
}
pub struct Hotkeys(Vec<i32>, hooks::Hooks, usize);
impl Hotkeys {
    pub fn register(config: &Workspace, only: Option<usize>) -> Result<Self, String> {
        config.validate()?;
        let mut keys = Self(
            vec![],
            hooks::Hooks::install(config, only)?,
            config.tasks.len(),
        );
        for (index, h) in config.bindings().enumerate() {
            if index >= 2 && only.is_some_and(|i| i != index - 2) {
                continue;
            }
            if index >= 2
                && (config.tasks[index - 2].while_held || matches!(h.key, Key::Side1 | Key::Side2))
            {
                continue;
            }
            let Key::Keyboard(key) = h.key else {
                return Err("只支持键盘热键".into());
            };
            let id = index as i32 + 1;
            let mods = h.modifiers.iter().fold(MOD_NOREPEAT, |mods, m| {
                mods | match m {
                    Modifier::Ctrl => MOD_CONTROL,
                    Modifier::Alt => MOD_ALT,
                    Modifier::Shift => MOD_SHIFT,
                    Modifier::Win => MOD_WIN,
                }
            });
            // 线程级注册，局部失败时也由 Drop 注销。
            unsafe { RegisterHotKey(None, id, mods, key.into()) }
                .map_err(|_| format!("热键被占用：{}", hotkey(h)))?;
            keys.0.push(id);
        }
        Ok(keys)
    }
    pub fn poll(&self) -> Vec<Control> {
        let mut msg = MSG::default();
        let mut actions = vec![];
        // 消息结构仅供本线程写入，同一批中优先处理急停。
        while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            match msg.wParam.0 {
                1 => return vec![Control::Stop],
                2 => actions.push(Control::Pause),
                n if (3..=self.2 + 2).contains(&n) => actions.push(Control::Toggle(n - 3)),
                _ => {}
            }
            if actions.len() > 64 {
                return vec![Control::Stop];
            }
        }
        if self.1.failed() {
            return vec![Control::Stop];
        }
        actions.extend(hooks::drain());
        actions
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        for id in self.0.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(None, id);
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub struct Target(HWND, u32);
impl Target {
    pub fn current() -> Option<Self> {
        // 系统拥有 HWND，仅作身份比较，不转移所有权。
        unsafe {
            let h = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if h.is_invalid()
                || pid == 0
                || pid == std::process::id()
                || h == GetShellWindow()
                || h == GetDesktopWindow()
            {
                return None;
            }
            Some(Self(h, pid))
        }
    }
    pub fn title(self) -> String {
        let mut buf = [0; 256];
        // 绑定时已排除本进程，窗口文本按缓冲区长度截断。
        let n = unsafe { GetWindowTextW(self.0, &mut buf) };
        format!(
            "{}  ·  PID {}",
            String::from_utf16_lossy(&buf[..n as usize]),
            self.1
        )
    }
    pub fn alive(self) -> bool {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.0, Some(&mut pid));
        }
        pid == self.1
    }
    pub fn ready_with(self, key: Key, held: &std::collections::HashSet<Key>) -> bool {
        let free = |k| {
            if held.contains(&k) {
                !hooks::physical(k)
            } else {
                unsafe { GetAsyncKeyState(hooks::vk(k) as i32) >= 0 }
            }
        };
        if let Key::Keyboard(v) = key {
            // 检查本任务输出键，避免覆盖用户按住的键。
            return Self::current() == Some(self) && free(Key::Keyboard(v));
        }
        let mut point = POINT::default();
        // 每批输入前检查前台、鼠标命中窗口及已按下的物理键。
        unsafe {
            Self::current() == Some(self)
                && GetCursorPos(&mut point).is_ok()
                && GetAncestor(WindowFromPoint(point), GA_ROOT) == self.0
                && [Key::Left, Key::Right, Key::Middle, key]
                    .into_iter()
                    .all(free)
        }
    }
}
pub fn modifier_down() -> bool {
    // Ctrl 和 Alt 也是控制快捷键的前缀，只暂缓发送，不改变暂停状态。
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0.into()) < 0 })
}
pub struct NativeInput;
fn mouse_event(e: &Event) -> Result<MOUSEINPUT, SendError> {
    use pulse::domain::Position;
    let invalid = || SendError {
        sent: 0,
        reason: "鼠标坐标或滚轮参数无效".into(),
    };
    let mut mouse = MOUSEINPUT::default();
    match e {
        Event::Scroll(n) => {
            mouse.dwFlags = MOUSEEVENTF_WHEEL;
            mouse.mouseData = n.checked_mul(120).ok_or_else(invalid)? as u32;
        }
        Event::Move(Position::Relative, x, y) => {
            mouse.dwFlags = MOUSEEVENTF_MOVE;
            mouse.dx = *x;
            mouse.dy = *y;
        }
        Event::Move(Position::Absolute, x, y) => {
            let axis = |p: i32, origin, size| {
                // 在整个虚拟桌面（含负原点）内归一化物理像素坐标。
                let (start, len) = unsafe { (GetSystemMetrics(origin), GetSystemMetrics(size)) };
                let offset = p as i64 - start as i64;
                if len < 2 || offset < 0 || offset >= len as i64 {
                    return Err(invalid());
                }
                Ok((offset * 65535 / (len as i64 - 1)) as i32)
            };
            mouse.dwFlags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
            mouse.dx = axis(*x, SM_XVIRTUALSCREEN, SM_CXVIRTUALSCREEN)?;
            mouse.dy = axis(*y, SM_YVIRTUALSCREEN, SM_CYVIRTUALSCREEN)?;
        }
        _ => return Err(invalid()),
    }
    Ok(mouse)
}
impl InputBackend for NativeInput {
    fn send(&mut self, _: Duration, events: &[Event]) -> Result<(), SendError> {
        let mut batch = [INPUT::default(); 2];
        if events.len() > 2 {
            return Err(SendError {
                sent: 0,
                reason: "事件数量超限".into(),
            });
        }
        for (slot, event) in batch.iter_mut().zip(events) {
            if matches!(event, Event::Move(..) | Event::Scroll(_)) {
                *slot = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: mouse_event(event)?,
                    },
                };
                continue;
            }
            if let Event::Up(k) = event
                && events.len() == 1
                && hooks::physical(*k)
            {
                // 用户已接管该键，让物理松开完成释放。
                return Ok(());
            }
            if let Event::Down(Key::Keyboard(v)) | Event::Up(Key::Keyboard(v)) = event {
                // 键盘事件与联合体 ki 对应，按下和释放一次提交。
                *slot = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY((*v).into()),
                            dwFlags: if matches!(event, Event::Up(_)) {
                                KEYEVENTF_KEYUP
                            } else {
                                Default::default()
                            },
                            ..Default::default()
                        },
                    },
                };
                continue;
            }
            let flags = match event {
                Event::Down(Key::Left) => MOUSEEVENTF_LEFTDOWN,
                Event::Up(Key::Left) => MOUSEEVENTF_LEFTUP,
                Event::Down(Key::Right) => MOUSEEVENTF_RIGHTDOWN,
                Event::Up(Key::Right) => MOUSEEVENTF_RIGHTUP,
                Event::Down(Key::Middle) => MOUSEEVENTF_MIDDLEDOWN,
                Event::Up(Key::Middle) => MOUSEEVENTF_MIDDLEUP,
                Event::Down(Key::Side1 | Key::Side2) => MOUSEEVENTF_XDOWN,
                Event::Up(Key::Side1 | Key::Side2) => MOUSEEVENTF_XUP,
                _ => {
                    return Err(SendError {
                        sent: 0,
                        reason: "不支持的鼠标动作".into(),
                    });
                }
            };
            *slot = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        mouseData: match event {
                            Event::Down(Key::Side1) | Event::Up(Key::Side1) => 1,
                            Event::Down(Key::Side2) | Event::Up(Key::Side2) => 2,
                            _ => 0,
                        },
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            };
        }
        // 联合体字段与 INPUT_MOUSE 匹配，切片只覆盖已初始化的事件。
        let sent = unsafe { SendInput(&batch[..events.len()], size_of::<INPUT>() as i32) } as usize;
        if sent != events.len() {
            return Err(SendError {
                sent,
                reason: "系统未接受全部输入，请检查目标权限和鼠标状态".into(),
            });
        }
        Ok(())
    }
}
