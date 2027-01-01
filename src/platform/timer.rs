//! 调度线程独占的单次定时器，不调整系统时钟分辨率。
use std::time::Duration;
use windows::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

pub struct Timer(HANDLE);
impl Timer {
    pub fn new() -> Option<Self> {
        // 无名、自动复位。旧系统不支持高精度标志时由调用方使用通道等待。
        unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .ok()
        .map(Self)
    }
    pub fn wait(&self, delay: Duration) -> bool {
        // 负值为相对时间，单位 100 ns。上层每次最多等待 10 ms。
        let due = -(delay.as_nanos().div_ceil(100) as i64);
        let wake = super::hooks::wake_handle();
        let handles = [self.0, wake.unwrap_or_default()];
        // 句柄在整个等待期间有效。热键与低级钩子消息可提前唤醒线程。
        unsafe {
            SetWaitableTimer(self.0, &due, 0, None, None, false).is_ok()
                && MsgWaitForMultipleObjectsEx(
                    Some(&handles[..1 + usize::from(wake.is_some())]),
                    20,
                    QS_HOTKEY | QS_SENDMESSAGE,
                    MWMO_INPUTAVAILABLE,
                ) != WAIT_FAILED
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        // 此句柄仅由 new 创建，未交给其他线程。
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
