//! Защита подключений в окне и голосом: какие подключения есть, что показать, что изменить, что сказать.

use super::*;
use crate::guard::center::{code, country_of, Level, News, Settings, Topic};
use crate::guard::data::{self, Can};
use crate::guard::journal::{self, Kind};
use crate::guard::keep::ms;
use crate::guard::links::{self, group_name, groups_of};
use crate::guard::meter::Sum;
use crate::guard::policy::{Action, Back, Family, Mode, Net, Own as Rule, Scope, Status, Use};
use crate::guard::registry::{self, Link, Place};
use crate::guard::road::{Cidr, Trust};
use crate::guard::voice::{Say, Span};
use crate::guard::{land, probe, profile, sim, upstream, waits, words, LANDS};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Deserialize, Serialize)]
struct Official {
    id: String,
    conns: Vec<String>,
    name: String,
    source: String,
    date: String,
    countries: Vec<String>,
}
/// Где поставщики работают по их собственным страницам. Обновляется вместе с программой: источник и дата видны в окне.
static OFFICIAL: LazyLock<Vec<Official>> = LazyLock::new(|| serde_json::from_str(include_str!("../data/official.json")).expect("data/official.json"));

const DAY: u64 = 86_400_000;
fn list(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}
/// «1,2 МБ»
fn size(n: u64) -> String {
    let (x, u) = if n < 1000 { return format!("{n} байт") } else if n < 1_000_000 { (n as f64 / 1e3, "КБ") } else if n < 1_000_000_000 { (n as f64 / 1e6, "МБ") } else { (n as f64 / 1e9, "ГБ") };
    format!("{} {u}", if x < 10.0 { format!("{x:.1}") } else { format!("{x:.0}") }.replace('.', ","))
}
fn day_start() -> u64 {
    let n = chrono::Local::now();
    n.date_naive().and_hms_opt(0, 0, 0).and_then(|d| d.and_local_timezone(chrono::Local).earliest()).map_or(ms().saturating_sub(DAY), |d| d.timestamp_millis() as u64)
}
/// Через запятую: такой список переводится по частям.
fn and(l: &[String]) -> String {
    l.join(", ")
}
fn downloads() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    Some(home.join("Downloads")).filter(|d| d.is_dir())
}
/// Настройки, которые меняет окно, и только они: остальное в файле защиты ему недоступно.
const KEYS: [&str; 46] = [
    "rules.mode", "rules.also", "rules.blocked", "rules.allowed", "rules.vpns", "rules.nets", "rules.ips_ok", "rules.ips_no", "rules.dns", "rules.scope", "rules.links", "rules.fresh", "rules.action", "rules.fail_open", "rules.cancel", "rules.back", "rules.lan", "rules.web", "rules.service",
    "at_start", "events", "sense", "notify", "tell", "sound", "voice", "mute", "locals", "every_s", "fresh_s", "limit_s", "tries", "need", "delay_s", "v4", "v6", "probe", "site", "endpoint", "renew", "log", "days", "hide_ip", "hide_net", "key", "rules.stopped",
];

impl App {
    // -- подключения ---------------------------------------------------------------------------

    /// Собрать подключения заново и рассказать о них защите. Дёшево: без перемен ничего не происходит.
    pub(super) fn sync_links(&self) {
        let cli = &self.brains.cli;
        let mut all: Vec<Link> = vec![];
        if cli.helper.ready() { all.push(links::plan("claude-plan")) }
        if cli.chatgpt.signed() { all.push(links::plan("chatgpt")) }
        if !self.brains.key.lock().unwrap().is_empty() { all.push(links::keyed("claude", "https://api.anthropic.com/v1", "")) }
        all.extend(self.cloud.all().iter().map(|l| links::keyed(&l.id, &l.url, &l.label)));
        all.extend(links::services());
        all.extend(links::server());
        let official = OFFICIAL.iter().flat_map(|o| all.iter().filter(|l| o.conns.iter().any(|c| c == l.id || c == links::base(l.id))).map(|l| (l.id.to_string(), o.countries.clone()))).collect::<HashMap<_, _>>();
        let before = registry::all().len();
        self.guard.sync(all);
        if before != registry::all().len() || before == 0 { self.guard.state.set_official(official) }
    }
    fn away(&self) -> Vec<&'static str> {
        self.guard.away().iter().map(|l| l.id).collect()
    }
    /// Подключённые сейчас и те, о ком остались записи.
    fn met<'a>(&self, more: impl Iterator<Item = &'a String>) -> Vec<&'static str> {
        let mut out = self.away();
        for m in more { let m = registry::id(m); if !out.contains(&m) { out.push(m) } }
        out
    }
    pub(super) fn wire_guard(self: &Arc<Self>) {
        let w = || Arc::downgrade(self);
        let g = &self.guard;
        *g.on_cut.lock().unwrap() = Arc::new(|no| crate::requests::cut(no));
        let a = w();
        *g.on_change.lock().unwrap() = Arc::new(move || if let Some(a) = a.upgrade() { a.panel.touch() });
        let a = w();
        *g.on_news.lock().unwrap() = Arc::new(move |n| if let Some(a) = a.upgrade() { a.say_news(n) });
        let a = w();
        *self.me.on_guard.lock().unwrap() = Arc::new(move |s| a.upgrade().ok_or("Программа закрывается.")?.guard_said(s));
        let a = w();
        *self.brains.on_local.lock().unwrap() = Arc::new(move |n| if let Some(a) = a.upgrade() { a.told_local(n) });
        g.state.set_local(self.brains.has_local());
        self.sync_links();
        g.start();
        let key = g.settings().key;
        if !key.is_empty() {
            if let Err(e) = (self.hotkey)(&key) { log::warn!("сочетание аварийной остановки не занято: {e}") }
        }
    }

    // -- сообщения -----------------------------------------------------------------------------

    /// Заголовок и текст: что случилось и что Кира сделала.
    fn news(&self, n: &News) -> (&'static str, String) {
        let who = groups_of(&n.links);
        let v = n.verdict.as_ref();
        let place = v.and_then(|v| v.country.as_deref()).map(land).unwrap_or_default();
        let why = match v.map(|v| v.status) {
            Some(Status::BlockedCountry) => format!("Страна подключения: {place}. Она не подходит под ваши правила."),
            Some(Status::Untrusted) => "Этой сети нет среди доверенных.".into(),
            Some(Status::BlockedIp) => "Внешний адрес не подходит под ваши правила.".into(),
            Some(Status::BlockedDns) => "Серверы DNS не из вашего списка.".into(),
            Some(Status::Offline) => "Интернета нет.".into(),
            _ => String::new(),
        };
        let then = if v.is_some_and(|v| v.local) { "Отвечаю моделью на этом компьютере." } else { "Быстрые команды работают." };
        let end = if n.back == Back::Auto { "Подключения вернутся сами, когда сеть подойдёт." } else { "Когда сеть подойдёт, спрошу вас." };
        match n.topic {
            Topic::Network => ("Сеть изменилась", format!("Приостановлено на время проверки: {who}.")),
            Topic::Stopped => ("Подключения приостановлены", format!("{why} Не используется: {who}. {then} {end}")),
            Topic::Vpn => ("VPN отключён", format!("Не используется: {who}. {then} {end}")),
            Topic::Trouble => ("Защита не смогла проверить сеть", format!("{why} Не используется: {who}. {then} {end}").trim().into()),
            Topic::Back => ("Сеть проверена", format!("Она подходит под ваши правила. Снова доступно: {who}.")),
            Topic::Ask => ("Возобновить подключения?", format!("{} Ждут вашего согласия: {who}. Нажмите «Возобновить» или скажите «возобнови подключения».", waits(v.and_then(|v| v.held)))),
            Topic::Warn => ("Сеть не подходит под правила", format!("{why} Но останавливать подключения вы не просили, поэтому работает: {who}.")),
            Topic::Shaky => ("Сеть часто меняется", "Подключение то пропадает, то возвращается. Я проверяю его каждый раз, но сообщать об этом пока не буду. Состояние видно в разделе AI Connection Guard.".into()),
        }
    }
    /// Уведомление защиты: в разговоре, от системы и, если просили, звуком и голосом. Голос — всегда здешний, в облако за ним не ходят.
    fn say_news(&self, n: &News) {
        let set = self.guard.settings();
        let (title, text) = self.news(n);
        log::info!("защита: {title}");
        let stopped = matches!(n.topic, Topic::Stopped | Topic::Vpn | Topic::Trouble);
        // Остановили ту, что выполняет просьбы, — готовим замену сразу.
        if let Some(id) = self.brains.uses().into_iter().find(|c| stopped && n.links.contains(c) && self.guard.state.ask(c).0.local) {
            let b = self.brains.clone();
            spawn("guard-spare", move || b.prepare(id));
        }
        if set.mute && stopped && !self.muted.load(Ordering::SeqCst) {
            self.mute(true);
            self.hushed.store(true, Ordering::SeqCst);
        } else if n.topic == Topic::Back && self.hushed.swap(false, Ordering::SeqCst) {
            self.mute(false);
        }
        if n.topic == Topic::Ask {
            self.panel.offer("Возобновить подключения", "guard_resume");
        } else if n.topic == Topic::Back {
            self.panel.edit(|s| if s.offer.as_ref().is_some_and(|o| o.1 == "guard_resume") { s.offer = None });
        }
        if set.notify {
            self.tell_all(title, &text, &set);
        }
    }
    fn tell_all(&self, title: &str, text: &str, set: &Settings) {
        let (t, x) = (self.ui(title), self.ui(text));
        self.panel.answer(&format!("{t}{} {x}", if t.ends_with('?') { "" } else { "." }));
        (self.notify)(&t, &x);
        if self.me.busy() { return }
        if let Some(s) = self.sound.lock().unwrap().speaker.clone().filter(|_| set.voice || set.sound) {
            if set.sound { s.chime() }
            if set.voice { s.say(&if self.me.english() { crate::lang::en(title) } else { title.to_string() }) }
        }
    }
    /// Вместо облачной отвечает модель на компьютере, или наоборот.
    pub(super) fn told_local(&self, name: Option<&str>) {
        let set = self.guard.settings();
        if set.notify && set.tell.local {
            match name {
                Some(n) => self.tell_all("Отвечает модель на этом компьютере", &format!("Просьбы выполняет {}. В интернет они не уходят.", crate::me::plain(n)), &set),
                None => self.tell_all("Снова отвечает облачная модель", "Подключение подходит под ваши правила.", &set),
            }
        }
    }

    // -- окно -------------------------------------------------------------------------------

    /// Почему защита неполная — словами.
    fn lacks(&self, why: &str) -> &'static str {
        match why {
            "door" => "Посредник не запустился, поэтому внешние подключения закрыты. Откройте Киру заново.",
            "unknown" => "Проверить сеть не удалось, поэтому подключения закрыты. Попробую ещё раз сам.",
            "probe" => "Правилам нужна страна или внешний адрес, а внешняя проверка выключена в разделе «Конфиденциальность».",
            "nap" => "Защита приостановлена вами.",
            "warn" => "Сеть не подходит под правила, но вы просили только предупреждать.",
            "nobody" => "Ни одно подключение не под защитой.",
            "empty" => "Условия не выбраны, поэтому останавливать нечего.",
            "open" => "Включён режим Fail Open: пока сеть не проверена, запросы уходят.",
            "cancel" => "Идущие запросы не обрываются.",
            "events" => "Событий сети нет, перемены видны с задержкой до двух секунд или только по расписанию.",
            "partial" => "Одно из подключений ходит в сеть через чужую программу: Кира может не отправить просьбу, но её соединения не видит.",
            "script" => "Прокси в системе задан сценарием (PAC). Кира его не выполняет и ходит напрямую.",
            _ => "",
        }
    }
    /// Для значка в меню: состояние, слово и пояснение.
    pub(super) fn guard_brief(&self) -> Value {
        let (level, why) = self.guard.level();
        let set = self.guard.settings();
        let r = &set.rules;
        let away = self.away();
        let shut: Vec<_> = away.iter().map(|c| (*c, self.guard.state.ask(c).0)).filter(|v| !v.1.allow).collect();
        let held = shut.iter().find(|v| v.1.status == Status::Waiting);
        let text = match level {
            Level::Protected => "Защита работает, подключения доступны.".to_string(),
            Level::Checking => "Проверяю сеть. Защищённые подключения ждут.".into(),
            Level::Limited => self.lacks(why.first().unwrap_or(&"")).into(),
            Level::Blocked if r.stop && set.lost => "Файл настроек защиты не прочитался, поэтому облачные подключения закрыты. Проверьте правила и верните подключения сами.".into(),
            Level::Blocked if r.stop => "Аварийная остановка: облачные подключения закрыты, пока вы их не вернёте.".into(),
            Level::Blocked => match held { Some(v) => format!("{} Подключения ждут вашего согласия.", waits(v.1.held)), None => shut.first().map(|v| words(&v.1, v.0)).unwrap_or_default() },
            Level::Local => "Полностью локальный режим: внешние подключения закрыты.".into(),
            Level::Disabled => "Защита подключений выключена.".into(),
            Level::Error => self.lacks(why.first().unwrap_or(&"")).into(),
        };
        json!({"level": level, "text": text, "why": why.iter().map(|w| self.lacks(w)).collect::<Vec<_>>(), "on": r.on, "stop": r.stop, "mode": r.mode, "nap": if r.nap > ms() { r.nap } else { 0 }, "held": held.is_some(), "greet": !set.greeted && !away.is_empty()})
    }
    fn control(&self, l: &Link) -> &'static str {
        if l.control == registry::Control::Partial {
            return "Модель вызывает программа Ollama. Кира не отправит ей просьбу и оборвёт ответ, но собственные соединения Ollama не видит.";
        }
        match l.id {
            "claude-plan" => "Запросы программы Claude Code, которую запускает Кира, идут через её посредника. Страница входа открывается в вашем браузере, и на неё защита не действует.",
            "chatgpt" => "Запросы к модели, список моделей и обновление входа идут через посредника. Страница входа открывается в вашем браузере, и на неё защита не действует.",
            _ if l.place == Place::Device => "Работает на этом компьютере: наружу ничего не уходит.",
            _ => "Все запросы этого подключения идут через посредника Киры.",
        }
    }
    fn row(&self, l: &Link, set: &Settings, has_local: bool) -> Value {
        let g = &self.guard;
        let v = g.state.ask(l.id).0;
        let r = &set.rules;
        let p = r.policy(l.id, Some(l), has_local);
        let proxy = Some(l).filter(|l| l.place == Place::Internet).and_then(|l| upstream::on_the_way(l.id, &l.host)).map(|p| p.key());
        json!({
            "id": l.id, "group": l.group, "group_name": l.group_name, "name": l.name, "host": l.host, "kind": l.kind, "auth": l.auth, "place": l.place, "process": l.process, "control": l.control, "control_note": self.control(l), "custom": l.custom,
            "by": r.each.get(l.id).map_or(Use::Common, |x| x.by), "chosen": r.scope == Scope::All || r.links.iter().any(|x| x == l.id), "guarded": p.is_some(), "policy": p, "asks": p.as_ref().is_some_and(|p| p.asks()), "idle": p.as_ref().is_some_and(|p| p.idle()),
            "allow": v.allow, "status": v.status, "country": v.country, "why": if v.allow { String::new() } else { words(&v, l.id) }, "local": v.local, "proxy": proxy, "stopped": r.stopped.iter().any(|x| x == l.id), "live": crate::requests::live(l.id),
        })
    }
    fn guard_show(&self) -> Value {
        let g = &self.guard;
        let (s, net, last) = (g.settings(), g.state.net(), g.last.lock().unwrap().clone());
        let paths = g.state.paths();
        let (level, _) = g.level();
        let fam = |f: &Family| match f { Family::In(c) => json!({"country": c}), Family::Unknown => json!({"unknown": true}), Family::Absent => Value::Null };
        let (v4, v6) = match &net { Net::Known { v4, v6 } => (fam(v4), fam(v6)), _ => (Value::Null, Value::Null) };
        let via: Vec<Value> = paths.via.iter().map(|(k, (f, ip))| json!({"proxy": k, "country": match f { Family::In(c) => Some(c), _ => None }, "ip": ip.map(|i| i.to_string())})).collect();
        let country = country_of(&net).or_else(|| paths.via.values().find_map(|f| match &f.0 { Family::In(c) => Some(c.clone()), _ => None }));
        let state = match &net { Net::New => "new", Net::Changed | Net::Checking => "checking", Net::Offline => "offline", Net::Failed => "failed", Net::Known { .. } => if country.is_some() { "known" } else if last.split { "split" } else { "unknown" } };
        let has_local = g.state.has_local();
        let conns: Vec<Value> = registry::all().iter().map(|l| self.row(l, &s, has_local)).collect();
        // Модели на этом компьютере, которые сейчас запущены.
        let near: Vec<Value> = self.engine.slots().iter().filter(|s| s.run.is_some()).map(|s| json!({"name": s.name})).collect();
        let mut spare: Vec<Value> = self.found.lock().unwrap().iter().filter(|l| l.error.is_empty() && !l.profile.foreign).map(|l| json!({"id": if self.is_light(&l.path) { "light".into() } else { format!("local:{}", l.path.display()) }, "name": l.name})).collect();
        spare.push(json!({"id": "server", "name": "Модель, загруженная в Strata, LM Studio или Ollama"}));
        let print = g.print();
        let log = g.journal.all();
        let when = |k: &[Kind]| log.iter().find(|e| k.contains(&e.kind)).map(|e| e.at);
        let (speech, voice) = { let s = self.sound.lock().unwrap(); (s.rec.is_some(), s.speaker.is_some()) };
        json!({
            "settings": s, "level": level, "state": state, "country": country, "v4": v4, "v6": v6, "via": via, "ip": paths.ip4.or(last.seen.v4).map(|i| i.to_string()), "ip6": paths.ip6.or(last.seen.v6).map(|i| i.to_string()),
            "at": last.at, "took_ms": last.took_ms, "fails": last.fails, "pace": *g.pace.lock().unwrap(), "conns": conns, "near": near, "spare": spare, "held": g.state.held(),
            "local": {"llm": has_local, "stt": speech, "tts": voice, "instead": self.brains.instead.lock().unwrap().clone().filter(|_| self.brains.uses().iter().any(|c| !g.state.ask(c).0.allow))},
            "roads": print.roads, "vpn": print.vpn(), "proxy": print.system.proxy, "script": print.system.script, "deaf": g.deaf.load(Ordering::SeqCst), "asks": g.asks(),
            "when": {"ip": when(&[Kind::Ip]), "country": when(&[Kind::Country]), "vpn": when(&[Kind::VpnOn, Kind::VpnOff]), "network": when(&[Kind::Network]), "dns": when(&[Kind::Dns])}, "event": log.iter().find(|e| e.kind.level() > journal::Level::Info),
            "ready": profile::READY, "door": g.door.is_some(), "geo": g.geo().month, "sites": probe::SITES.iter().map(|s| s.name).collect::<Vec<_>>(), "official": *OFFICIAL, "now": ms(), "tab": std::mem::take(&mut *self.page_ask.lock().unwrap()),
        })
    }
    fn guard_use(&self, a: &Value) -> Value {
        let now = ms();
        let (from, to) = match a["span"].as_str().unwrap_or("session") {
            "hour" => (now.saturating_sub(3_600_000), now),
            "today" => (day_start(), now),
            "week" => (now.saturating_sub(7 * DAY), now),
            "month" => (now.saturating_sub(30 * DAY), now),
            "own" => (a["from"].as_u64().unwrap_or(0), a["to"].as_u64().unwrap_or(now).min(now)),
            _ => (0, now),
        };
        let m = &self.guard.meter;
        let session = from == 0;
        let by = if session { m.session() } else { m.over(from, to) };
        let rows = self.guard.door.as_ref().map(|d| d.rows()).unwrap_or_default();
        let (recent, _) = crate::requests::look();
        let (last, hosts) = (m.last(), m.hosts());
        let model = |id: &str| recent.iter().find(|r| r.conn == id).map(|r| r.model.clone()).unwrap_or_default();
        let nets: Vec<Value> = self.met(by.keys()).into_iter().map(|c| {
            let s = by.get(c).cloned().unwrap_or_default();
            let v = self.guard.state.ask(c).0;
            json!({"id": c, "group": links::group(c), "name": links::name(c), "model": model(c), "status": v.status, "allow": v.allow, "live": crate::requests::live(c), "last": last.get(c), "hosts": hosts.get(c), "sum": s, "stopped": self.guard.state.rules().stopped.iter().any(|x| x == c), "why": if v.allow { String::new() } else { words(&v, c) }})
        }).collect();
        let began = now - self.guard.began.elapsed().as_millis() as u64;
        let chart = m.chart(if session { began } else { from }, to, 48);
        json!({
            "nets": nets, "chart": chart, "from": if session { began } else { from }, "to": to, "session": session,
            "wires": rows.iter().map(|r| json!({"id": r.id, "conn": r.conn, "host": r.host, "sent": r.sent, "got": r.got, "for_s": r.for_s})).collect::<Vec<_>>(),
            "ops": recent.iter().filter(|r| !r.conn.is_empty()).take(40).collect::<Vec<_>>(),
        })
    }
    fn guard_data(&self) -> Value {
        let given = self.guard.meter.given();
        let nets: Vec<Value> = self.met(given.keys()).into_iter().map(|c| {
            let rows: Vec<Value> = data::ALL.iter().map(|(t, id, name, _)| {
                let g = given.get(c).and_then(|x| x.get(*id));
                let state = match (g, data::can(c, *t)) { (Some(_), _) => "sent", (_, Can::Never) => "never", (_, Can::Unknown) => "unknown", (_, Can::Needed) => if given.contains_key(c) { "unseen" } else { "maybe" } };
                json!({"id": id, "name": name, "state": state, "last": g.map(|g| g.last), "times": g.map(|g| g.times), "bytes": g.map(|g| g.bytes), "who": g.map(|g| g.who.clone())})
            }).collect();
            json!({"id": c, "name": links::name(c), "rows": rows, "partial": c == "claude-plan"})
        }).collect();
        json!({"nets": nets})
    }
    fn save_file(&self, name: &str, text: &str) -> Result<String, String> {
        let dir = downloads().unwrap_or_else(|| self.cfg.read().unwrap().home.clone());
        let path = dir.join(name);
        std::fs::write(&path, text).map_err(|e| format!("Не получилось сохранить файл: {e}"))?;
        let _ = self.desktop.reveal(&path.to_string_lossy());
        Ok(path.to_string_lossy().into_owned())
    }
    /// Записать таблицу или JSON в «Загрузки». Адресов, ключей, слов просьб и названий аккаунтов в них нет.
    fn guard_export(&self, a: &Value) -> Result<String, String> {
        let csv = a["format"] == "csv";
        // Аккаунт человек мог назвать по-своему: в файл идёт только поставщик.
        let plain = |c: &str| format!("{}{}", links::group(c), c.find('.').map_or("", |i| &c[i..]));
        let time = |t: u64| chrono::DateTime::from_timestamp_millis(t as i64).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        let (what, text) = if a["what"] == "use" {
            let now = ms();
            let by = self.guard.meter.over(now.saturating_sub(30 * DAY), now);
            if csv {
                let mut t = vec![["Подключение", "Просьб", "Успешно", "С ошибкой", "Отменено", "Предотвращено", "Повторов", "Отправлено, байт", "Получено, байт", "Токенов в просьбах", "Токенов в ответах"].map(String::from).to_vec()];
                t.extend(by.iter().map(|(c, s)| { let mut r = vec![plain(c)]; r.extend([s.asked, s.ok, s.failed, s.cancelled, s.prevented, s.retries, s.sent, s.got, s.tokens_in, s.tokens_out].map(|n| n.to_string())); r }));
                ("use", journal::csv(&t))
            } else {
                ("use", serde_json::to_string_pretty(&json!({"days": 30, "connections": by.iter().map(|(c, s)| json!({"connection": plain(c), "sum": s})).collect::<Vec<_>>()})).map_err(|e| e.to_string())?)
            }
        } else {
            let all = self.guard.journal.all();
            let kind = |k: Kind| serde_json::to_value(k).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            // Имя модели на компьютере может содержать путь или имя человека.
            let note = |e: &journal::Entry| if e.kind == Kind::ToLocal { String::new() } else { e.note.clone() };
            let conns = |e: &journal::Entry| e.conns.iter().map(|c| plain(c)).collect::<Vec<_>>();
            if csv {
                let mut t = vec![["Время", "Событие", "Важность", "Подключения", "Подробности", "Причина", "Действие", "Результат", "Сколько раз"].map(String::from).to_vec()];
                t.extend(all.iter().map(|e| vec![time(e.at), kind(e.kind), format!("{:?}", e.kind.level()).to_lowercase(), conns(e).join(", "), note(e), e.why.clone(), e.act.clone(), e.done.clone(), e.times.to_string()]));
                ("log", journal::csv(&t))
            } else {
                ("log", serde_json::to_string_pretty(&all.iter().map(|e| json!({"time": time(e.at), "event": e.kind, "level": e.kind.level(), "connections": conns(e), "note": note(e), "reason": e.why, "action": e.act, "result": e.done, "times": e.times})).collect::<Vec<_>>()).map_err(|e| e.to_string())?)
            }
        };
        self.save_file(&format!("Kira-guard-{what}-{}.{}", chrono::Local::now().format("%Y-%m-%d-%H%M%S"), if csv { "csv" } else { "json" }), &text)
    }
    /// Сведения для разбора неполадки: без адресов, имён сетей, аккаунтов и моделей.
    fn guard_info(&self) -> String {
        let g = &self.guard;
        let (s, p, (level, why)) = (g.settings(), g.print(), g.level());
        // Замки берём по одному и сразу отпускаем: внутри одного выражения они держались бы до его конца.
        let last = g.last.lock().unwrap().clone();
        let pace = *g.pace.lock().unwrap();
        let way = |w: &Option<crate::guard::road::Way>| w.as_ref().map_or("none".into(), |w| format!("{:?}, gateway: {}", w.face.kind, w.gate.is_some()));
        let mut t = vec![
            format!("Kira {} · {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH),
            format!("Guard: {level:?} {}", why.join(", ")),
            format!("Mode: {:?}, profile: {}, checks: {}", s.rules.mode, if profile::READY.contains(&s.profile.as_str()) { &s.profile } else { "own" }, serde_json::to_string(&s.rules.also).unwrap_or_default()),
            format!("Lists: blocked {}, allowed {}, networks {}, addresses {}/{}, DNS {}", s.rules.blocked.len(), s.rules.allowed.len(), s.rules.nets.len(), s.rules.ips_ok.len(), s.rules.ips_no.len(), s.rules.dns.len()),
            format!("IPv4: {}; IPv6: {}; VPN interfaces: {}; DNS servers: {}; system proxy: {}; PAC: {}", way(&p.roads.v4), way(&p.roads.v6), p.roads.vpns.len(), p.roads.dns.len(), !p.system.proxy.is_empty(), p.system.script),
            format!("Events: {}, last check: {} ms, failures: {}, pace: {}", !g.deaf.load(Ordering::SeqCst), last.took_ms.round(), last.fails, serde_json::to_string(&pace).unwrap_or_default()),
        ];
        t.extend(registry::all().iter().map(|l| format!("{} [{:?}, {:?}, {:?}]: {}", links::group(l.id), l.auth, l.place, l.control, code(g.state.ask(l.id).0.status))));
        t.join("\n")
    }
    /// Имитации. Настоящая сеть, настоящие соединения и нейросети в них не участвуют.
    fn guard_test(&self, what: &str, id: &str) -> Result<Value, String> {
        let g = &self.guard;
        let mut r = g.settings().rules;
        r.on = true;
        let official = OFFICIAL.iter().flat_map(|o| registry::all().iter().filter(|l| o.conns.iter().any(|c| c == links::base(l.id))).map(|l| (l.id.to_string(), o.countries.clone())).collect::<Vec<_>>()).collect::<HashMap<_, _>>();
        let local = g.state.has_local();
        let guarded: Vec<Arc<Link>> = g.away().into_iter().filter(|l| r.guarded(l.id, Some(l))).collect();
        let first = if id.is_empty() { guarded.first().map_or("simulation", |l| l.id) } else { registry::get(id).ok_or("Такого подключения нет.")?.id };
        let mut rows: Vec<sim::Row> = match what {
            "all" => sim::ALL.iter().map(|w| sim::run(w, first, &r, &official, local)).collect(),
            // Все правила: у каждого подключения — его собственные.
            "rules" => g.away().iter().map(|l| sim::Row { id: "rules".into(), link: l.id.into(), ..sim::run("blocked", l.id, &r, &official, local) }).collect(),
            w if sim::ALL.contains(&w) => vec![sim::run(w, first, &r, &official, local)],
            _ => return Err("Такой проверки нет.".into()),
        };
        // Обещали ответить моделью на компьютере — спросим её по-настоящему.
        let mut answer = Value::Null;
        if what == "fallback" {
            let t = Instant::now();
            let said = self.brains.try_local(first);
            answer = match &said { Ok((n, _)) => json!({"model": n, "ms": t.elapsed().as_millis() as u64}), Err(e) => json!({"error": e}) };
            if let (Some(x), Err(e)) = (rows.first_mut(), &said) {
                if x.want != sim::End::Open && r.action != Some(Action::Wait) { (x.ok, x.why) = (false, e.clone()) }
            }
        }
        g.journal.add(Kind::Test, &[], &format!("{} {}/{}", what, rows.iter().filter(|r| r.ok).count(), rows.len()));
        Ok(json!({"rows": rows, "answer": answer, "names": rows.iter().filter(|r| !r.link.is_empty()).map(|r| (r.link.clone(), links::name(&r.link))).collect::<HashMap<_, _>>()}))
    }

    /// Аварийная остановка: закрыть всё, отменить ответы, входы и подготовку чужих программ.
    pub fn stop_all(self: &Arc<Self>) -> Result<(), String> {
        let r = self.guard.stop(true);
        self.brains.cli.cut();
        self.talk_stop.store(true, Ordering::SeqCst);
        let me = self.clone();
        // Завершение чужой программы может ждать: остановка от этого не зависит, она уже действует.
        spawn("guard-stop", move || {
            me.brains.cli.helper.stop();
            me.brains.cli.chatgpt.stop_login();
        });
        self.panel.touch();
        r.map(|_| ())
    }
    pub fn stopped(&self) -> bool {
        self.guard.state.rules().stop
    }
    pub(super) fn mute(&self, on: bool) {
        self.muted.store(on, Ordering::SeqCst);
        if let Some(m) = &self.sound.lock().unwrap().mic {
            m.muted.store(on, Ordering::SeqCst);
        }
        self.panel.touch();
    }

    pub(super) fn call_guard(self: &Arc<Self>, cmd: &str, a: &Value) -> Result<Value, String> {
        let g = &self.guard;
        let s = |k: &str| a[k].as_str().unwrap_or("");
        let on = a["on"].as_bool().unwrap_or(false);
        let done = |r: Result<Settings, String>| r.map(|_| Value::Null);
        match cmd {
            "guard" => { self.sync_links(); Ok(self.guard_show()) }
            "guard_lands" => Ok(json!(*LANDS)),
            "guard_use" => Ok(self.guard_use(a)),
            "guard_data" => Ok(self.guard_data()),
            "guard_log" => Ok(json!(g.journal.all().iter().map(|e| { let mut v = json!(e); v["level"] = json!(e.kind.level()); v }).collect::<Vec<_>>())),
            "guard_log_clear" => g.journal.clear().map(|_| Value::Null),
            "guard_use_clear" => g.meter.clear().map(|_| Value::Null),
            "guard_export" => self.guard_export(a).map(|p| json!(p)),
            "guard_info" => Ok(json!(self.guard_info())),
            "guard_test" => self.guard_test(s("what"), s("id")),
            "guard_check" => {
                if !g.settings().probe && g.asks() {
                    return Err("Внешняя проверка адреса выключена в разделе «Конфиденциальность».".into());
                }
                g.want();
                Ok(Value::Null)
            }
            "guard_turn" => done(g.turn(on)),
            "guard_local" => done(g.local_only(on)),
            "guard_stop_all" => if on { self.stop_all().map(|_| Value::Null) } else { self.panel.no_offer(); g.resume(); done(g.stop(false)) },
            "guard_nap" => done(g.nap(a["minutes"].as_u64().unwrap_or(0).min(1440) as u32)),
            "guard_pause" => done(g.stop_some(&[registry::get(s("id")).ok_or("Такого подключения нет.")?.id.to_string()], on)),
            "guard_resume" => {
                g.resume();
                self.panel.no_offer();
                Ok(Value::Null)
            }
            "guard_reset" => done(g.reset()),
            "guard_geo" => {
                g.renew(true);
                Ok(Value::Null)
            }
            "guard_stop" => {
                // Одна просьба; если у подключения идёт только она, рвём и саму связь.
                if let Some(id) = a["id"].as_u64() {
                    if let Some((c, true)) = crate::requests::stop(id) {
                        if let Some(d) = &g.door { d.cut_all(c); }
                    }
                } else if let (Some(id), Some(d)) = (a["wire"].as_u64(), &g.door) {
                    d.cut(id);
                }
                Ok(Value::Null)
            }
            "guard_first" => {
                // Ответ на окно первой настройки: включить с выбранным или пропустить.
                let mode: Mode = serde_json::from_value(a["mode"].clone()).unwrap_or(Mode::Block);
                let (countries, chosen, local) = (list(&a["countries"]), list(&a["links"]), a["local"].as_bool().unwrap_or(true));
                if on && matches!(mode, Mode::Block | Mode::Allow) && countries.is_empty() {
                    return Err("Выберите хотя бы одну страну.".into());
                }
                let all = self.away();
                done(g.edit(|x| {
                    x.greeted = true;
                    if on {
                        (x.rules.on, x.rules.mode) = (true, mode);
                        if mode == Mode::Allow { x.rules.allowed = countries } else { x.rules.blocked = countries }
                        (x.rules.scope, x.rules.links) = if all.iter().all(|i| chosen.iter().any(|c| c == i)) { (Scope::All, vec![]) } else { (Scope::Chosen, chosen) };
                        x.rules.action = if local { None } else { Some(Action::Wait) };
                    }
                }))
            }
            "guard_rule" => {
                let id = registry::get(s("id")).ok_or("Такого подключения нет.")?.id.to_string();
                let r: Rule = serde_json::from_value(a["rule"].clone()).map_err(|_| "Правило не распознано.")?;
                done(g.edit(|x| if r == Rule::default() { x.rules.each.remove(&id); } else { x.rules.each.insert(id, r); }))
            }
            "guard_trust" => {
                // Запомнить сеть, в которой компьютер сейчас.
                let w = g.print().roads;
                let w = w.v4.or(w.v6).ok_or("Сейчас компьютер не подключён к сети.")?;
                let name: String = s("name").trim().chars().take(40).collect();
                let t = Trust::of(&w, if name.is_empty() { &w.face.title } else { &name });
                if t.mac.is_empty() && w.face.kind != crate::guard::road::Wire::Vpn && a["sure"] != true {
                    return Err("Шлюз этой сети не ответил, поэтому узнать её надёжно нельзя. Попробуйте ещё раз через несколько секунд.".into());
                }
                done(g.edit(|x| if !x.rules.nets.iter().any(|n| Trust { name: String::new(), ..n.clone() } == Trust { name: String::new(), ..t.clone() }) { x.rules.nets.push(t) }))
            }
            "guard_profile" => match s("do") {
                "choose" => done(g.choose(s("name"))),
                "save" => g.profiles(|x| profile::save(x, s("name"))).map(|n| json!(n)),
                "rename" => g.profiles(|x| profile::rename(x, s("name"), s("to"))).map(|_| Value::Null),
                "drop" => g.profiles(|x| { profile::remove(x, s("name")); Ok(()) }).map(|_| Value::Null),
                "import" => {
                    let p = Path::new(s("path"));
                    if std::fs::metadata(p).map_or(true, |m| m.len() > 200_000) { return Err("Это не профиль AI Connection Guard.".into()) }
                    let t = std::fs::read_to_string(p).map_err(|_| "Файл не читается.")?;
                    g.profiles(|x| profile::import(x, &t)).map(|n| json!(n))
                }
                "export" => {
                    let t = profile::export(&g.settings(), s("name"))?;
                    let file: String = s("name").chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
                    self.save_file(&format!("Kira-guard-profile-{file}.json"), &t).map(|p| json!(p))
                }
                _ => Err("Такой команды нет.".into()),
            },
            "guard_set" => self.guard_set(s("key"), &a["value"]),
            _ => Err("Такой команды нет.".into()),
        }
    }
    fn guard_set(self: &Arc<Self>, k: &str, v: &Value) -> Result<Value, String> {
        let g = &self.guard;
        let all = |f: fn(&str) -> bool| list(v).iter().find(|x| !f(x)).cloned();
        match k {
            "proxy" => {
                let id = registry::get(v["id"].as_str().unwrap_or("")).ok_or("Такого подключения нет.")?.id.to_string();
                let p = v["proxy"].as_str().unwrap_or("").trim().to_string();
                if !p.is_empty() && upstream::Proxy::parse(&p).is_none() {
                    return Err("Адрес прокси не распознан. Пример: http://192.168.1.5:3128 или socks5://127.0.0.1:1080.".into());
                }
                if p.contains('@') {
                    return Err("Прокси с паролем здесь не хранится: файл настроек не зашифрован. Задайте его в системе или в переменной HTTPS_PROXY.".into());
                }
                return g.edit(|s| if p.is_empty() { s.proxies.remove(&id); } else { s.proxies.insert(id, p); }).map(|_| Value::Null);
            }
            "rules.ips_ok" | "rules.ips_no" | "rules.dns" => if let Some(x) = all(|x| Cidr::parse(x).is_some()) {
                return Err(format!("Адрес не распознан: {}. Примеры: 203.0.113.7, 203.0.113.0/24, 2001:db8::/32.", crate::ru::cut(&x, 40)));
            },
            "endpoint" => {
                let u = v.as_str().unwrap_or("");
                if !u.is_empty() && !(u.starts_with("https://") && u.len() < 300 && reqwest::Url::parse(u).is_ok_and(|u| u.username().is_empty() && u.password().is_none())) {
                    return Err("Нужен адрес https без имени и пароля. Сайт должен отвечать одним IP-адресом.".into());
                }
            }
            "key" => (self.hotkey)(v.as_str().unwrap_or(""))?,
            _ if !KEYS.contains(&k) => return Err("Такой настройки нет.".into()),
            _ => {}
        }
        let mut bad = false;
        let now = g.edit(|s| {
            let mut x = json!(s);
            let mut at = &mut x;
            for p in k.split('.') { at = &mut at[p] }
            *at = v.clone();
            match serde_json::from_value(x) { Ok(x) => *s = x, Err(_) => bad = true }
        })?;
        if bad {
            return Err("Такого значения нет.".into());
        }
        // Меняется сам вопрос — спрашиваем заново.
        if matches!(k, "v4" | "v6" | "site" | "endpoint" | "need" | "probe") && g.watching() {
            g.want();
        }
        drop(now);
        Ok(Value::Null)
    }

    // -- голосом ----------------------------------------------------------------------------

    fn guard_said(self: &Arc<Self>, s: Say) -> Result<String, String> {
        let g = &self.guard;
        let here = self.away();
        let set = g.settings();
        let r = &set.rules;
        let local = r.on && r.mode == Mode::LocalOnly;
        let lands_now = |l: &[String]| and(&l.iter().map(|c| land(c)).collect::<Vec<_>>());
        let checked = || {
            // Ждём именно новую проверку: прошлая ничего не скажет о том, что сейчас.
            let from = g.state.ended();
            g.want();
            if !set.probe { return Err("Внешняя проверка адреса выключена в разделе «Конфиденциальность».") }
            if !g.state.wait_after(from, Duration::from_secs(set.limit_s as u64 + 3)) { return Err("Проверка не успела закончиться. Повторите через минуту.") }
            let net = g.state.net();
            country_of(&net).or_else(|| g.state.paths().via.values().find_map(|f| match &f.0 { Family::In(c) => Some(c.clone()), _ => None })).ok_or(if net == Net::Offline { "Похоже, интернета нет: сайты проверки не отвечают." } else { "Не удалось определить страну подключения." })
        };
        let names = |b: &[&str]| and(&b.iter().map(|b| group_name(b).to_string()).collect::<Vec<_>>());
        Ok(match s {
            Say::Turn(true) => {
                let s = g.turn(true)?;
                if g.level().1.contains(&"empty") {
                    self.me.show_page("guard");
                    return Ok("Защита включена, но условия не выбраны. Выберите их в окне или скажите, например, «добавь страну Китай».".into());
                }
                let who = groups_of(&here.iter().copied().filter(|c| s.rules.guarded(c, registry::get(c).as_deref())).collect::<Vec<_>>());
                format!("Защита включена.{}", if who.is_empty() { " Защищённых нейросетей пока нет.".into() } else { format!(" Под защитой: {who}.") })
            }
            Say::Turn(false) => {
                g.turn(false)?;
                "Защита подключений выключена.".into()
            }
            Say::Status => {
                let b = self.guard_brief();
                format!("{}{}", b["text"].as_str().unwrap_or(""), country_of(&g.state.net()).map(|c| format!(" Страна подключения — {}.", land(&c))).unwrap_or_default())
            }
            Say::Nap(0) => {
                g.nap(0)?;
                "Защита снова работает.".into()
            }
            Say::Nap(_) if !r.on => "Защита подключений выключена.".into(),
            Say::Nap(n) => {
                g.nap(n)?;
                format!("Защита приостановлена. Минут до возвращения: {n}.")
            }
            Say::Vpn => {
                let p = g.print();
                if p.vpn() { "VPN включён, и подключение идёт через него.".into() } else if !p.roads.vpns.is_empty() { "VPN включён, но подключение идёт мимо него.".into() } else { "Включённого VPN не вижу.".into() }
            }
            Say::Profile(id) => {
                g.choose(id)?;
                let s = g.turn(true)?;
                format!("Профиль защиты изменён.{}", if s.rules.mode == Mode::Trusted && s.rules.nets.is_empty() { " Доверенных сетей пока нет, поэтому подключения закрыты. Добавьте сеть в окне." } else { "" })
            }
            Say::Test => {
                let v = self.guard_test("all", "")?;
                let rows = v["rows"].as_array().cloned().unwrap_or_default();
                let good = rows.iter().filter(|r| r["ok"] == true).count();
                *self.page_ask.lock().unwrap() = "diag".into();
                self.me.show_page("guard");
                format!("Проверка без смены сети: сработало {good} из {}. Подробности в окне.", rows.len())
            }
            Say::Check => {
                let c = checked()?;
                let shut: Vec<&str> = here.iter().copied().filter(|c| !g.state.ask(c).0.allow).collect();
                format!("Страна подключения — {}. {}", land(&c), if shut.is_empty() { "Подключения доступны.".into() } else { format!("Приостановлено: {}.", groups_of(&shut)) })
            }
            Say::Country => {
                let c = match country_of(&g.state.net()) { Some(c) if !g.state.old() => c, _ => checked()? };
                format!("Страна подключения — {}.", land(&c))
            }
            Say::Ip => {
                checked()?;
                let l = g.last.lock().unwrap().seen.clone();
                l.v4.or(l.v6).or(l.via.first().map(|x| x.1)).map(|i| format!("Ваш адрес в интернете: {i}.")).ok_or("Не удалось узнать адрес.")?
            }
            Say::Connected if here.is_empty() => "Облачные нейросети не подключены.".into(),
            Say::Connected => format!("Подключены: {}.", and(&here.iter().map(|c| links::name(c)).collect::<Vec<_>>())),
            Say::Protected => {
                let l: Vec<&str> = here.iter().copied().filter(|c| r.guarded(c, registry::get(c).as_deref())).collect();
                if !r.on { "Защита подключений выключена.".into() } else if local { "Включён полностью локальный режим: внешние подключения закрыты.".into() } else if l.is_empty() { "Ни одна подключённая нейросеть не защищена.".into() } else { format!("Под защитой: {}.", groups_of(&l)) }
            }
            Say::Only(b) => {
                let l = links::of_groups(&b);
                if l.is_empty() { return Err(format!("Не подключено: {}.", names(&b))) }
                g.edit(|s| (s.rules.scope, s.rules.links, s.rules.on, s.greeted) = (Scope::Chosen, l, true, true))?;
                format!("Теперь под защитой только {}.", names(&b))
            }
            Say::Protect(b, on) => {
                let l = links::of_groups(&b);
                if l.is_empty() { return Err(format!("Не подключено: {}.", names(&b))) }
                let all: Vec<String> = here.iter().map(|x| x.to_string()).collect();
                g.edit(|s| {
                    let now = if s.rules.scope == Scope::All { all } else { std::mem::take(&mut s.rules.links) };
                    s.rules.links = now.into_iter().filter(|x| !l.contains(x)).collect();
                    s.rules.scope = Scope::Chosen;
                    if on {
                        s.rules.links.extend(l);
                        (s.rules.on, s.greeted) = (true, true);
                    }
                })?;
                format!("{}: {}.", if on { "Защита включена" } else { "Защита снята" }, names(&b))
            }
            Say::Countries(l, add) => {
                let s = g.edit(|s| {
                    let to = if s.rules.mode == Mode::Allow { &mut s.rules.allowed } else { &mut s.rules.blocked };
                    to.retain(|c| !l.contains(c));
                    if add { to.extend(l.iter().cloned()) }
                })?;
                let allow = s.rules.mode == Mode::Allow;
                let now = if allow { &s.rules.allowed } else { &s.rules.blocked };
                let off = if !s.rules.on { " Сама защита сейчас выключена." } else { "" };
                if now.is_empty() && allow { format!("Список разрешённых стран пуст: защищённые подключения закрыты.{off}") } else if now.is_empty() { format!("В списке больше нет стран: ограничений по стране нет.{off}") } else { format!("Готово. {}: {}.{off}", if allow { "Разрешены" } else { "В списке" }, lands_now(now)) }
            }
            Say::Which => {
                self.me.show_page("guard");
                "Назовите страну: например, «добавь Китай в список стран». Или выберите её в окне.".into()
            }
            Say::List => {
                let l = if r.mode == Mode::Allow { &r.allowed } else { &r.blocked };
                if l.is_empty() { "Страны не выбраны.".into() } else { format!("В списке: {}.", lands_now(l)) }
            }
            Say::Pause(true) => {
                self.stop_all()?;
                "Все облачные запросы остановлены. Чтобы вернуть их, скажите: возобнови подключения.".into()
            }
            Say::Pause(false) => {
                g.stop(false)?;
                g.resume();
                self.panel.no_offer();
                let shut: Vec<&str> = here.iter().copied().filter(|c| !g.state.ask(c).0.allow).collect();
                if shut.is_empty() { "Облачные запросы снова разрешены.".into() } else { words(&g.state.ask(shut[0]).0, shut[0]) }
            }
            Say::PauseOne(b, on) => {
                let l = links::of_groups(&[b]);
                if l.is_empty() { return Err(format!("Не подключено: {}.", names(&[b]))) }
                g.stop_some(&l, on)?;
                if on { format!("Остановлено: {}.", group_name(b)) } else {
                    let v = l.iter().map(|c| (c, g.state.ask(c).0)).find(|v| !v.1.allow);
                    v.map_or_else(|| format!("Снова разрешено: {}.", group_name(b)), |(c, v)| words(&v, c))
                }
            }
            Say::Local(on) => {
                g.local_only(on)?;
                if !on { "Полностью локальный режим выключен.".into() } else if self.brains.has_local() { "Включён полностью локальный режим. Отвечать буду моделью на этом компьютере.".into() } else { "Включён полностью локальный режим. Речь и голос работают на компьютере, а модели для ответов на нём нет, поэтому работают только быстрые команды. Модель нужно скачать до включения этого режима.".into() }
            }
            Say::Activity => {
                *self.page_ask.lock().unwrap() = "net".into();
                self.me.show_page("guard");
                "Открываю сетевую активность.".into()
            }
            Say::Sent(b, span) => {
                let now = ms();
                let (from, when) = match span { Span::Today => (day_start(), "Сегодня"), Span::Week => (now.saturating_sub(7 * DAY), "За неделю"), Span::Month => (now.saturating_sub(30 * DAY), "За 30 дней") };
                let by = g.meter.over(from, now);
                let mut t = Sum::default();
                for (_, s) in by.iter().filter(|(c, _)| b.is_none_or(|b| links::group(c) == b)) {
                    (t.sent, t.got, t.asked) = (t.sent + s.sent, t.got + s.got, t.asked + s.asked);
                }
                let to = b.map_or("облачные нейросети", group_name);
                if t.sent + t.got == 0 { format!("{when} в {to} ничего не отправлялось.") } else { format!("{when} в {to} отправлено {}, получено {}. Просьб: {}.", size(t.sent), size(t.got), t.asked) }
            }
            Say::Given(b) => {
                let given = g.meter.given();
                let mut names: Vec<&str> = vec![];
                for (_, by) in given.iter().filter(|(c, _)| b.is_none_or(|b| links::group(c) == b)) {
                    names.extend(data::ALL.iter().filter(|x| by.contains_key(x.1)).map(|x| x.2).filter(|n| !names.contains(n)).collect::<Vec<_>>());
                }
                *self.page_ask.lock().unwrap() = "privacy".into();
                self.me.show_page("guard");
                let to = b.map_or("облачные нейросети", group_name);
                if names.is_empty() { format!("В {to} пока ничего не отправлялось.") } else { format!("В {to} уходило: {}. Подробности в окне.", and(&names.iter().map(|n| { let mut c = n.chars(); c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>())) }
            }
            Say::Why(b) => {
                let mine: Vec<&str> = here.iter().copied().filter(|c| b.is_none_or(|b| links::group(c) == b)).collect();
                match mine.iter().map(|c| (*c, g.state.ask(c).0)).find(|v| !v.1.allow) {
                    Some((c, v)) => words(&v, c),
                    None if mine.is_empty() => b.map_or("Облачные нейросети не подключены.".into(), |b| format!("Не подключено: {}. Это делается в настройках.", group_name(b))),
                    None => "Защита его не останавливает. Если он не отвечает, дело в интернете, в лимите подписки или в самом сервисе.".into(),
                }
            }
        })
    }
}
