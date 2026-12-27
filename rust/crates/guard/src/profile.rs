//! Профили защиты: готовые и свои. Профиль меняет поведение, а доверенные сети, адреса и отдельные правила остаются у человека
//! и в файл профиля не попадают никогда.

use super::center::{Sense, Settings};
use super::policy::{Action, Back, Checks, Mode, Scope};
use serde::{Deserialize, Serialize};

/// Готовые, в том порядке, как их видит человек.
pub const READY: [&str; 6] = ["standard", "strict", "vpn", "trusted", "local", "custom"];

/// То, что профиль меняет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub mode: Mode,
    pub also: Checks,
    pub blocked: Vec<String>,
    pub allowed: Vec<String>,
    pub scope: Scope,
    pub action: Option<Action>,
    pub fail_open: bool,
    pub cancel: bool,
    pub back: Back,
    pub lan: bool,
    pub web: bool,
    pub need: u32,
    pub delay_s: u32,
    pub sense: Sense,
    pub v4: bool,
    pub v6: bool,
    pub every_s: u32,
    pub fresh_s: u32,
    pub limit_s: u32,
    pub tries: u32,
}
impl Default for Setup {
    fn default() -> Self {
        Setup::of(&Settings::default())
    }
}
impl Setup {
    pub fn of(s: &Settings) -> Setup {
        let r = &s.rules;
        Setup {
            mode: r.mode, also: r.also, blocked: r.blocked.clone(), allowed: r.allowed.clone(), scope: r.scope, action: r.action, fail_open: r.fail_open, cancel: r.cancel, back: r.back, lan: r.lan, web: r.web,
            need: s.need, delay_s: s.delay_s, sense: s.sense, v4: s.v4, v6: s.v6, every_s: s.every_s, fresh_s: s.fresh_s, limit_s: s.limit_s, tries: s.tries,
        }
    }
    pub fn put(&self, s: &mut Settings) {
        let (r, x) = (&mut s.rules, self.clone());
        (r.mode, r.also, r.blocked, r.allowed, r.scope, r.action) = (x.mode, x.also, x.blocked, x.allowed, x.scope, x.action);
        (r.fail_open, r.cancel, r.back, r.lan, r.web) = (x.fail_open, x.cancel, x.back, x.lan, x.web);
        (s.need, s.delay_s, s.sense, s.v4, s.v6, s.every_s, s.fresh_s, s.limit_s, s.tries) = (x.need, x.delay_s, x.sense, x.v4, x.v6, x.every_s, x.fresh_s, x.limit_s, x.tries);
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub set: Setup,
}

/// Применить готовый профиль. Страны и выбор подключений остаются.
pub fn ready(id: &str, s: &mut Settings) -> bool {
    let firm = |s: &mut Settings| {
        (s.rules.fail_open, s.rules.cancel, s.v4, s.v6) = (false, true, true, true);
        if s.rules.action == Some(Action::Warn) { s.rules.action = None }
    };
    // Локальный режим условий не проверяет: из него возвращаемся к тому, что было.
    let checked = |s: &mut Settings| if s.rules.mode == Mode::LocalOnly { s.rules.mode = if s.was.1 == Mode::LocalOnly { Mode::Block } else { s.was.1 } };
    match id {
        "standard" => {
            firm(s);
            checked(s);
            (s.rules.back, s.need, s.delay_s, s.sense) = (Back::Auto, 1, 0, Sense::Normal);
        }
        "strict" => {
            firm(s);
            checked(s);
            (s.rules.back, s.need, s.delay_s, s.sense) = (Back::Ask, 2, 0, Sense::High);
        }
        "vpn" | "trusted" => {
            firm(s);
            s.rules.mode = if id == "vpn" { Mode::Vpn } else { Mode::Trusted };
            (s.rules.back, s.need, s.delay_s, s.sense) = (Back::Auto, 1, 0, Sense::Normal);
        }
        "local" => {
            if s.rules.mode != Mode::LocalOnly { s.was = (s.rules.on, s.rules.mode) }
            s.rules.mode = Mode::LocalOnly;
        }
        "custom" => {}
        _ => return false,
    }
    s.profile = id.into();
    true
}
/// Настройки поменяли руками: готовый профиль перестаёт быть собой, а свой — запоминает перемену.
pub fn follow(s: &mut Settings) {
    let now = Setup::of(s);
    if READY.contains(&s.profile.as_str()) {
        let mut x = s.clone();
        ready(&s.profile.clone(), &mut x);
        if Setup::of(&x) != now { s.profile = "custom".into() }
    } else if let Some(p) = s.profiles.iter_mut().find(|p| p.name == s.profile) {
        p.set = now;
    } else {
        s.profile = "custom".into();
    }
}
fn free(s: &Settings, name: &str) -> String {
    let base: String = name.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string();
    let base = if base.is_empty() || READY.contains(&base.as_str()) { "Profile".to_string() } else { base };
    let taken = |n: &str| s.profiles.iter().any(|p| p.name == n);
    if !taken(&base) { return base }
    (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or(base)
}
/// Больше своих профилей не бывает.
const MOST: usize = 50;
/// Сохранить нынешнее под новым именем и перейти на него.
pub fn save(s: &mut Settings, name: &str) -> Result<String, String> {
    if s.profiles.len() >= MOST { return Err("Профилей слишком много. Удалите ненужные.".into()) }
    let name = free(s, name);
    s.profiles.push(Profile { name: name.clone(), set: Setup::of(s) });
    s.profile = name.clone();
    Ok(name)
}
pub fn choose(s: &mut Settings, name: &str) -> Result<(), String> {
    if ready(name, s) { return Ok(()) }
    let p = s.profiles.iter().find(|p| p.name == name).cloned().ok_or("Такого профиля нет.")?;
    p.set.put(s);
    s.profile = p.name;
    Ok(())
}
pub fn rename(s: &mut Settings, from: &str, to: &str) -> Result<(), String> {
    let at = s.profiles.iter().position(|p| p.name == from).ok_or("Готовый профиль переименовать нельзя.")?;
    if from == to { return Ok(()) }
    let to = free(s, to);
    if s.profile == from { s.profile = to.clone() }
    s.profiles[at].name = to;
    Ok(())
}
pub fn remove(s: &mut Settings, name: &str) {
    s.profiles.retain(|p| p.name != name);
    if s.profile == name { s.profile = "custom".into() }
}
/// Файл профиля: поведение и страны. Сетей, адресов, подключений, аккаунтов и ключей в нём нет.
pub fn export(s: &Settings, name: &str) -> Result<String, String> {
    let set = if s.profile == name { Setup::of(s) } else if let Some(p) = s.profiles.iter().find(|p| p.name == name) { p.set.clone() } else {
        let mut x = s.clone();
        if !ready(name, &mut x) { return Err("Такого профиля нет.".into()) }
        Setup::of(&x)
    };
    serde_json::to_string_pretty(&serde_json::json!({"format": "ai-connection-guard-profile", "version": 1, "name": name, "set": set})).map_err(|e| e.to_string())
}
pub fn import(s: &mut Settings, text: &str) -> Result<String, String> {
    let bad = || "Это не профиль AI Connection Guard.".to_string();
    if text.len() > 200_000 { return Err(bad()) }
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| bad())?;
    if v["format"] != "ai-connection-guard-profile" || v["version"] != 1 { return Err(bad()) }
    let set: Setup = serde_json::from_value(v["set"].clone()).map_err(|_| bad())?;
    if s.profiles.len() >= MOST { return Err("Профилей слишком много. Удалите ненужные.".into()) }
    let name = free(s, v["name"].as_str().unwrap_or(""));
    // Только в список: чужой файл сам ничего не включает.
    s.profiles.push(Profile { name: name.clone(), set });
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ready_ones_keep_the_lists_and_notice_changes() {
        let mut s = Settings::default();
        s.rules.on = true;
        s.rules.blocked = vec!["RU".into()];
        for (id, mode) in [("strict", Mode::Block), ("vpn", Mode::Vpn), ("trusted", Mode::Trusted), ("local", Mode::LocalOnly), ("standard", Mode::Trusted)] {
            choose(&mut s, id).unwrap();
            assert_eq!((s.profile.as_str(), s.rules.mode, s.rules.blocked.len()), (id, mode, 1), "{id}");
            let was = s.clone();
            follow(&mut s);
            assert_eq!(s, was, "{id}: применённый профиль — это он сам");
        }
        s.rules.blocked.push("CN".into());
        follow(&mut s);
        assert_eq!(s.profile, "standard", "выбор стран профиль не меняет");
        s.rules.fail_open = true;
        follow(&mut s);
        assert_eq!(s.profile, "custom");
    }
    #[test]
    fn own_ones_travel_without_personal_things() {
        let mut s = Settings::default();
        s.rules.nets = vec![super::super::road::Trust { name: "Дом".into(), mac: "aa:bb:cc:00:11:22".into(), gate: "192.168.1.1".into(), ..Default::default() }];
        (s.rules.ips_ok, s.rules.links) = (vec!["77.1.2.3".into()], vec!["openai.2".into()]);
        s.rules.blocked = vec!["CN".into()];
        s.need = 3;
        let n = save(&mut s, "Работа").unwrap();
        assert_eq!((n.as_str(), save(&mut s, "Работа").unwrap().as_str()), ("Работа", "Работа 2"));
        s.need = 4;
        follow(&mut s);
        assert_eq!((s.profiles[0].set.need, s.profiles[1].set.need), (3, 4), "меняется только выбранный");
        rename(&mut s, "Работа 2", "Дача").unwrap();
        assert!(s.profile == "Дача" && rename(&mut s, "strict", "x").is_err());
        let t = export(&s, "Дача").unwrap();
        for bad in ["aa:bb", "192.168", "77.1", "openai", "Дом"] { assert!(!t.contains(bad), "в файле есть {bad}") }
        let mut other = Settings::default();
        assert_eq!(import(&mut other, &t).unwrap(), "Дача");
        assert!(other.profile != "Дача" && !other.rules.on, "чужой профиль сам не включается");
        choose(&mut other, "Дача").unwrap();
        assert_eq!((other.need, other.rules.blocked.clone()), (4, vec!["CN".to_string()]));
        for bad in ["", "{}", "[1]", "{\"format\":\"ai-connection-guard-profile\",\"version\":1,\"set\":{\"mode\":\"x\"}}"] { assert!(import(&mut other, bad).is_err(), "{bad}") }
        remove(&mut other, "Дача");
        assert!(other.profiles.is_empty() && other.profile == "custom" && export(&other, "Дача").is_err());
    }
}
