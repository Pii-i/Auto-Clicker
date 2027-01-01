//! 连点工作区只保存编辑参数，绝不恢复热键注册或运行状态。
use pulse::{
    domain::{Hotkey, Key, Modifier, Settings},
    scheduler::click::{Clicks, Plan},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub path: String,
    pub title: Option<String>,
}
impl Binding {
    pub fn accepts(&self, path: &str, title: &str) -> bool {
        self.path.eq_ignore_ascii_case(path) && self.title.as_deref().is_none_or(|s| s == title)
    }
    pub fn label(&self) -> String {
        let name = self.path.rsplit('\\').next().unwrap_or(&self.path);
        self.title
            .as_ref()
            .map_or_else(|| name.into(), |t| format!("{name} · {t}"))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(default)]
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<pulse::domain::Action>>,
    #[serde(default)]
    pub target: Option<Binding>,
    #[serde(default)]
    pub delay_ms: Option<u32>,
    #[serde(default)]
    pub while_held: bool,
    #[serde(default)]
    pub game_mode: bool,
    pub name: String,
    pub plan: Plan,
    pub toggle: Hotkey,
}
pub fn game_interval(ms: u32) -> u32 {
    ms.max(80)
}
const GAME_HOLD_MS: u32 = 40;
pub fn mouse_timing(mut plan: Plan, game_mode: bool) -> Plan {
    if game_mode && !matches!(plan.button, Key::Keyboard(_)) {
        plan.interval_ms = game_interval(plan.interval_ms);
        plan.hold_ms = GAME_HOLD_MS;
    }
    plan
}
impl Entry {
    pub fn game_active(&self) -> bool {
        self.game_mode && self.actions.is_none() && !matches!(self.plan.button, Key::Keyboard(_))
    }
    pub fn timing(&self) -> Plan {
        let mut plan = self.plan;
        if self.actions.is_some() {
            plan.hold_ms = 0
        } else {
            plan = mouse_timing(plan, self.game_mode);
        }
        plan
    }
    pub fn delay(&self) -> u32 {
        self.delay_ms
            .unwrap_or(if self.while_held { 0 } else { 300 })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    #[serde(default)]
    pub sound: crate::sound::Settings,
    #[serde(default)]
    pub minimize_to_tray: bool,
    version: u8,
    pub settings: Settings,
    pub tasks: Vec<Entry>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            version: 1,
            sound: Default::default(),
            minimize_to_tray: false,
            settings: Settings::default(),
            tasks: vec![Entry {
                id: 1,
                actions: None,
                target: None,
                delay_ms: None,
                while_held: false,
                game_mode: false,
                name: "任务 1".into(),
                plan: Plan::default(),
                toggle: Hotkey {
                    key: Key::Keyboard(119),
                    modifiers: vec![],
                },
            }],
        }
    }
}
pub fn key_name(key: Key) -> String {
    match key {
        Key::Keyboard(16) => "Shift".into(),
        Key::Keyboard(17) => "Ctrl".into(),
        Key::Keyboard(18) => "Alt".into(),
        Key::Keyboard(13) => "Enter".into(),
        Key::Keyboard(9) => "Tab".into(),
        Key::Keyboard(32) => "空格".into(),
        Key::Keyboard(v @ 96..=105) => format!("Num {}", v - 96),
        Key::Keyboard(v @ 112..=122) => format!("F{}", v - 111),
        Key::Keyboard(v @ (48..=57 | 65..=90)) => char::from(v).to_string(),
        Key::Left => "左键".into(),
        Key::Middle => "中键".into(),
        Key::Right => "右键".into(),
        Key::Side1 => "侧键 1".into(),
        Key::Side2 => "侧键 2".into(),
        _ => "不支持".into(),
    }
}
pub fn hotkey(h: &Hotkey) -> String {
    let mut parts = h
        .modifiers
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>();
    parts.push(key_name(h.key));
    parts.join(" + ")
}
impl Workspace {
    pub fn referenced(&self, index: usize) -> bool {
        use pulse::domain::{Action, Op};
        fn contains(list: &[Action], id: u64) -> bool {
            list.iter().any(|a| match &a.op {
                Op::Call(other) => *other == id,
                Op::Loop { actions, .. } => contains(actions, id),
                _ => false,
            })
        }
        self.tasks.iter().any(|t| {
            t.actions
                .as_ref()
                .is_some_and(|a| contains(a, self.tasks[index].id))
        })
    }
    pub fn bindings(&self) -> impl Iterator<Item = &Hotkey> {
        [&self.settings.emergency, &self.settings.pause]
            .into_iter()
            .chain(self.tasks.iter().map(|t| &t.toggle))
    }
    pub fn add(&mut self) {
        if self.tasks.len() >= 16 {
            return;
        }
        let mut occupied = HashSet::new();
        for t in &self.tasks {
            if t.actions.is_some()
                && let Ok(program) = crate::sequence::Program::compile(self, t.id)
            {
                occupied.extend(program.keys);
            } else {
                occupied.insert(t.plan.button);
            }
        }
        let Some(v) = (112..=122)
            .rev()
            .chain(65..=90)
            .chain(48..=57)
            .chain(96..=105)
            .find(|v| {
                let key = Key::Keyboard(*v);
                self.bindings().all(|h| h.key != key) && !occupied.contains(&key)
            })
        else {
            return;
        };
        self.tasks.push(Entry {
            id: (1..=17)
                .find(|id| self.tasks.iter().all(|t| t.id != *id))
                .unwrap_or(17),
            actions: None,
            target: None,
            delay_ms: None,
            while_held: false,
            game_mode: false,
            name: format!("任务 {}", self.tasks.len() + 1),
            plan: Plan::default(),
            toggle: Hotkey {
                key: Key::Keyboard(v),
                modifiers: vec![],
            },
        })
    }
    pub fn duplicate(&mut self, index: usize) -> usize {
        let old = self.tasks.len();
        if index >= old || old >= 16 {
            return index;
        }
        self.add();
        if self.tasks.len() == old {
            return index;
        }
        let mut copy = self.tasks[index].clone();
        copy.id = self.tasks[old].id;
        copy.name = format!("{} 副本", copy.name.chars().take(27).collect::<String>());
        copy.toggle = self.tasks[old].toggle.clone();
        self.tasks[old] = copy;
        self.tasks[index + 1..].rotate_right(1);
        index + 1
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 || !(1..=16).contains(&self.tasks.len()) {
            return Err("版本不支持或任务数量超限".into());
        }
        let mut seen = HashSet::new();
        for (index, h) in self.bindings().enumerate() {
            let mut m = h.modifiers.clone();
            m.sort();
            m.dedup();
            let side = matches!(h.key, Key::Side1 | Key::Side2);
            if side && (index < 2 || !m.is_empty())
                || !matches!(
                    h.key,
                    Key::Keyboard(48..=57 | 65..=90 | 96..=105 | 112..=122)|Key::Side1|Key::Side2
                )
                || m.len() != h.modifiers.len()
                || m.contains(&Modifier::Win)
                || (m.contains(&Modifier::Alt) && h.key == Key::Keyboard(115))
            {
                return Err(format!("无效或保留热键：{}", hotkey(h)));
            }
            if !seen.insert((m, h.key)) {
                return Err(format!("热键重复：{}", hotkey(h)));
            }
        }
        let mut ids = HashSet::new();
        for (i, t) in self.tasks.iter().enumerate() {
            if t.id == 0 || !ids.insert(t.id) {
                return Err("任务编号重复或无效".into());
            }
            if t.delay() > 3_600_000 {
                return Err("启动延迟最多一小时".into());
            }
            if t.target.as_ref().is_some_and(|b| {
                b.path.trim().is_empty()
                    || b.path.len() > 2048
                    || b.title
                        .as_ref()
                        .is_some_and(|s| s.is_empty() || s.len() > 1024)
            }) {
                return Err("窗口绑定无效，请重新选择".into());
            }
            if t.actions.is_none() && !t.game_active() && t.plan.hold_ms >= t.plan.interval_ms {
                return Err(format!("{} 的按下时长须小于执行间隔", t.name));
            }
            if t.while_held && !t.toggle.modifiers.is_empty() {
                return Err("按住触发请使用单键或鼠标侧键".into());
            }
            if t.name.trim().is_empty()
                || t.name.chars().count() > 30
                || !(10..=60000).contains(&t.plan.interval_ms)
                || Clicks::new(t.timing(), Duration::ZERO).is_none()
                || t.plan.count.is_some_and(|n| n > 1_000_000)
            {
                return Err(format!("请检查任务 {} 的名称和参数", i + 1));
            }
            if t.actions.is_some() {
                crate::sequence::Program::compile(self, t.id)
                    .map_err(|e| format!("{} · {e}", t.name))?;
            } else if self.bindings().any(|h| h.key == t.plan.button) {
                return Err(format!("{} 的输出与热键主键冲突", t.name));
            }
        }
        Ok(())
    }
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Pulse").join("workspace.json"))
}
pub fn load(file: &Path) -> io::Result<Workspace> {
    let bytes = fs::read(file)?;
    if bytes.len() > pulse::domain::MAX_BYTES {
        return Err(io::Error::other("工作区过大"));
    }
    let mut data: Workspace = serde_json::from_slice(&bytes)?;
    if data.tasks.iter().all(|t| t.id == 0 && t.actions.is_none()) {
        for (i, t) in data.tasks.iter_mut().enumerate() {
            t.id = i as u64 + 1;
        }
    }
    data.validate().map_err(io::Error::other)?;
    Ok(data)
}
pub fn save(file: &Path, data: &Workspace) -> io::Result<()> {
    data.validate().map_err(io::Error::other)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut out = fs::File::create(&tmp)?;
    let bytes = serde_json::to_vec_pretty(data)?;
    if bytes.len() > pulse::domain::MAX_BYTES {
        return Err(io::Error::other("工作区超过 4 MiB"));
    }
    out.write_all(&bytes)?;
    out.sync_all()?;
    drop(out);
    if file.exists() {
        load(file)?;
        fs::copy(file, file.with_extension("bak"))?;
    }
    fs::rename(tmp, file)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_preserves_parameters_and_changes_shortcut() {
        let mut w = Workspace::default();
        w.tasks[0].delay_ms = Some(900);
        w.tasks[0].target = Some(Binding {
            path: "C:\\Test.exe".into(),
            title: Some("Alpha".into()),
        });
        w.add();
        let second = w.tasks[1].clone();
        assert_eq!(w.duplicate(0), 1);
        assert_eq!(w.tasks[2], second);
        assert_eq!(w.tasks[1].target, w.tasks[0].target);
        assert_eq!(w.tasks[1].delay(), 900);
        assert_ne!(w.tasks[1].toggle, w.tasks[0].toggle);
        w.validate().unwrap();
        w.tasks.swap(0, 1);
        let restored: Workspace = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(restored, w);
    }
    #[test]
    fn target_requires_path_and_optional_exact_title() {
        let mut b = Binding {
            path: "C:\\Test.exe".into(),
            title: Some("Alpha".into()),
        };
        assert!(b.accepts("c:\\TEST.EXE", "Alpha"));
        assert!(!b.accepts("D:\\Test.exe", "Alpha"));
        assert!(!b.accepts("C:\\Test.exe", "Alpha 2"));
        b.title = None;
        assert!(b.accepts("C:\\Test.exe", "Alpha 2"));
    }
    #[test]
    fn old_delay_defaults_and_bounds() {
        let mut w = Workspace::default();
        assert_eq!(w.tasks[0].delay(), 300);
        w.tasks[0].while_held = true;
        assert_eq!(w.tasks[0].delay(), 0);
        w.tasks[0].delay_ms = Some(3_600_001);
        assert!(w.validate().is_err());
    }
    #[test]
    fn legacy_settings_and_side_binding() {
        let mut old = serde_json::to_value(Workspace::default()).unwrap();
        old.as_object_mut().unwrap().remove("minimize_to_tray");
        let entry = &mut old["tasks"][0];
        entry.as_object_mut().unwrap().remove("while_held");
        for field in ["duration_ms", "hold_ms"] {
            entry["plan"].as_object_mut().unwrap().remove(field);
        }
        let mut cfg: Workspace = serde_json::from_value(old).unwrap();
        assert_eq!(cfg, Workspace::default());
        cfg.tasks[0].while_held = true;
        cfg.tasks[0].toggle.key = Key::Side1;
        cfg.validate().unwrap();
        cfg.tasks[0].plan.button = Key::Side1;
        assert!(cfg.validate().is_err());
    }
    #[test]
    fn validate_bindings() {
        let mut w = Workspace::default();
        w.add();
        w.validate().unwrap();
        w.tasks[1].toggle = w.settings.pause.clone();
        w.tasks[1].toggle.modifiers.reverse();
        assert!(w.validate().is_err());
        w.tasks.pop();
        w.tasks[0].plan.button = w.settings.emergency.key;
        assert!(w.validate().is_err());
    }
    #[test]
    fn save_backup_and_protect_corrupt() {
        let d = std::env::temp_dir().join(format!("pulse-test-{}", std::process::id()));
        fs::create_dir(&d).unwrap();
        let file = d.join("workspace.json");
        let mut w = Workspace::default();
        save(&file, &w).unwrap();
        w.add();
        save(&file, &w).unwrap();
        assert_eq!(load(&file).unwrap(), w);
        assert_eq!(
            load(&file.with_extension("bak")).unwrap(),
            Workspace::default()
        );
        fs::write(&file, b"bad").unwrap();
        assert!(save(&file, &w).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"bad");
        for f in fs::read_dir(&d).unwrap() {
            fs::remove_file(f.unwrap().path()).unwrap()
        }
        fs::remove_dir(d).unwrap();
    }
}

#[cfg(test)]
mod game_tests {
    use super::*;
    #[test]
    fn legacy_game_toggle_roundtrip() {
        let mut json = serde_json::to_value(Workspace::default()).unwrap();
        json["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("game_mode");
        let mut w: Workspace = serde_json::from_value(json).unwrap();
        let t = &mut w.tasks[0];
        assert!(!t.game_mode);
        t.plan.interval_ms = 10;
        t.plan.hold_ms = 3;
        t.game_mode = true;
        assert_eq!((t.timing().interval_ms, t.timing().hold_ms), (80, 40));
        let mut restored: Workspace =
            serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored, w);
        let t = &mut restored.tasks[0];
        t.game_mode = false;
        assert_eq!((t.timing().interval_ms, t.timing().hold_ms), (10, 3));
    }
    #[test]
    fn compatibility_only_for_simple_mouse() {
        let mut w = Workspace::default();
        let t = &mut w.tasks[0];
        t.game_mode = true;
        for k in [Key::Left, Key::Right, Key::Middle, Key::Side1, Key::Side2] {
            t.plan.button = k;
            assert_eq!((t.timing().interval_ms, t.timing().hold_ms), (100, 40));
        }
        t.plan.button = Key::Keyboard(65);
        assert_eq!(t.timing(), t.plan);
        t.plan.button = Key::Left;
        t.actions = Some(vec![]);
        assert_eq!(t.timing(), t.plan);
    }
}
