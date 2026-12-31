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
pub struct Entry {
    #[serde(default)]
    pub while_held: bool,
    pub name: String,
    pub plan: Plan,
    pub toggle: Hotkey,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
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
            minimize_to_tray: false,
            settings: Settings::default(),
            tasks: vec![Entry {
                while_held: false,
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
    pub fn bindings(&self) -> impl Iterator<Item = &Hotkey> {
        [&self.settings.emergency, &self.settings.pause]
            .into_iter()
            .chain(self.tasks.iter().map(|t| &t.toggle))
    }
    pub fn add(&mut self) {
        let Some(v) = (112..=122).rev().chain(65..=90).find(|v| {
            let key = Key::Keyboard(*v);
            self.bindings().all(|h| h.key != key) && self.tasks.iter().all(|t| t.plan.button != key)
        }) else {
            return;
        };
        self.tasks.push(Entry {
            while_held: false,
            name: format!("任务 {}", self.tasks.len() + 1),
            plan: Plan::default(),
            toggle: Hotkey {
                key: Key::Keyboard(v),
                modifiers: vec![],
            },
        })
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
        for (i, t) in self.tasks.iter().enumerate() {
            if t.while_held && !t.toggle.modifiers.is_empty() {
                return Err("按住触发请使用单键或鼠标侧键".into());
            }
            if t.name.trim().is_empty()
                || t.name.chars().count() > 30
                || Clicks::new(t.plan, Duration::ZERO).is_none()
                || t.plan.count.is_some_and(|n| n > 1_000_000)
            {
                return Err(format!("请检查任务 {} 的名称和参数", i + 1));
            }
            if self.bindings().any(|h| h.key == t.plan.button) {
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
    if bytes.len() > 65536 {
        return Err(io::Error::other("工作区过大"));
    }
    let data: Workspace = serde_json::from_slice(&bytes)?;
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
    out.write_all(&serde_json::to_vec_pretty(data)?)?;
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
