//! 仅列出当前用户可查询、含标题的可见顶层窗口。
use super::*;
use crate::workspace::Binding;
use windows::{
    Win32::System::Threading::*,
    core::{BOOL, PWSTR},
};

pub(super) fn image(pid: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    // 仅查询可执行文件路径，成功打开的句柄在任何返回路径上均关闭。
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let result =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        result.ok()?;
    }
    String::from_utf16(&path[..n as usize]).ok()
}
impl Target {
    fn caption(self) -> Option<String> {
        let mut title = [0u16; 1026];
        // 参数为本地缓冲，禁止把截断的标题当作精确匹配。
        let n = unsafe { GetWindowTextW(self.0, &mut title) } as usize;
        if n == 0 || n >= title.len() - 1 {
            return None;
        }
        let title = String::from_utf16(&title[..n]).ok()?;
        (title.len() <= 1024).then_some(title)
    }
    pub fn matches(self, binding: Option<&Binding>) -> bool {
        let Some(rule) = binding else { return true };
        image(self.1).is_some_and(|path| rule.accepts(&path, &self.caption().unwrap_or_default()))
    }
    pub fn caption_matches(self, binding: Option<&Binding>) -> bool {
        binding
            .and_then(|b| b.title.as_ref())
            .is_none_or(|t| self.caption().as_ref() == Some(t))
    }
}
pub struct Candidate {
    pub rule: Binding,
    pub pid: u32,
}
pub fn list() -> Vec<Candidate> {
    unsafe extern "system" fn visit(h: HWND, param: LPARAM) -> BOOL {
        // EnumWindows 同步调用。param 仅在本调用栈有效且由本线程独占。
        unsafe {
            let items = &mut *(param.0 as *mut Vec<Candidate>);
            let mut pid = 0;
            if IsWindowVisible(h).as_bool()
                && GetWindowThreadProcessId(h, Some(&mut pid)) != 0
                && pid != std::process::id()
                && h != GetShellWindow()
                && let Some(title) = Target(h, pid).caption()
                && let Some(path) = image(pid)
                && path.len() <= 2048
            {
                items.push(Candidate {
                    rule: Binding {
                        path,
                        title: Some(title),
                    },
                    pid,
                });
            }
            BOOL::from(items.len() < 512)
        }
    }
    let mut items: Vec<Candidate> = vec![];
    unsafe {
        let _ = EnumWindows(
            Some(visit),
            LPARAM((&mut items as *mut Vec<Candidate>) as isize),
        );
    }
    items.sort_by_cached_key(|c| c.rule.label().to_lowercase());
    items
}
