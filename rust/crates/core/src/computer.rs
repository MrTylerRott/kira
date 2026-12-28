//! Музыка, переключатели и системные команды: сделать, посмотреть, что вышло, и сказать об этом честно.

use crate::actions::{Action, Origin};
use crate::executor::{encode, halt, no, seen, yes, Executor, Outcome};
use crate::ru::{cut, latin, norm, similar};
use crate::rx;
use crate::safety::{self, Context, Verdict};
use crate::screen::{Element, Player, Res};
use crate::system;
use std::time::{Duration, Instant};

/// Как программу называют вслух и как она зовёт себя в системе.
const PLAYERS: [(&str, &str); 26] = [
    ("спотифай", "spotify"), ("спотифае", "spotify"), ("спотифаи", "spotify"), ("спотик", "spotify"), ("яндекс музыка", "яндекс музыка"), ("яндекс музыке", "яндекс музыка"), ("яндекс музыку", "яндекс музыка"), ("эпл мьюзик", "music"), ("apple music", "music"),
    ("ютуб", "browser"), ("ютубе", "browser"), ("youtube", "browser"), ("ютьюб", "browser"), ("ютьюбе", "browser"), ("браузер", "browser"), ("браузере", "browser"), ("хром", "chrome"), ("хроме", "chrome"), ("гугл хром", "chrome"), ("эдж", "msedge"),
    ("огнелис", "firefox"), ("вк", "browser"), ("вконтакте", "browser"), ("влс", "vlc"), ("телеграме", "telegram"), ("телеграм", "telegram"),
];
const BROWSERS: [&str; 10] = ["chrome", "chromium", "edge", "firefox", "opera", "brave", "vivaldi", "browser", "yandex", "safari"];

/// Та ли это программа: «спотифай» и `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify` — одно и то же.
pub fn same_player(said: &str, p: &Player) -> bool {
    let said = norm(said);
    let want = PLAYERS.iter().find(|x| x.0 == said).map_or(said.as_str(), |x| x.1);
    let (id, app) = (p.id.to_lowercase(), norm(&p.app));
    if want == "browser" {
        return BROWSERS.iter().any(|b| id.contains(b) || app.contains(b));
    }
    if want.chars().count() < 3 {
        return app == want;
    }
    id.contains(want) || app.contains(want) || id.contains(&latin(want)) || similar(want, &p.app) >= 0.75
}

/// Насколько название похоже на просьбу: доля слов просьбы, которые в нём есть.
fn fits(want: &str, name: &str) -> f64 {
    let (name, slim) = (norm(name), latin(name));
    let words: Vec<String> = norm(want).split_whitespace().filter(|w| !["песня", "песню", "трек", "группа", "группы", "исполнитель", "the", "by", "и"].contains(w)).map(String::from).collect();
    if words.is_empty() {
        return 0.0;
    }
    let hit = words.iter().filter(|w| {
        let stem = cut(w, w.chars().count().saturating_sub(1).max(3));
        name.split(|c: char| !c.is_alphanumeric()).any(|x| x.starts_with(&stem)) || slim.split(|c: char| !c.is_alphanumeric()).any(|x| similar(&latin(w), x) >= 0.8)
    }).count();
    hit as f64 / words.len() as f64
}

/// Кнопка «Включить трек «…» исполнителя …» рядом с нужной песней.
fn play_button<'a>(items: &'a [Element], want: &str) -> Option<&'a Element> {
    let mut best: Option<(f64, &Element)> = None;
    for e in items {
        let n = norm(&e.name);
        if !["Button", "SplitButton"].contains(&e.kind.as_str()) || !crate::ru::is(rx!(r"^(?:включить|воспроизвести|слушать|играть|проиграть|play|listen)(?!\w)"), &n) {
            continue;
        }
        let mut s = fits(want, &n);
        if s < 0.6 {
            continue;
        }
        // Просили песню, а не альбом или исполнителя с тем же названием.
        if crate::ru::is(rx!(r"^\w+ (?:трек|песню|song|track)(?!\w)"), &n) {
            s += 0.1;
        }
        if best.is_none_or(|b| s > b.0) {
            best = Some((s, e));
        }
    }
    best.map(|b| b.1)
}

fn song(p: &Player) -> String {
    let t = cut(p.title.trim(), 80);
    match (t.is_empty(), p.artist.trim()) {
        (true, _) => p.app.clone(),
        (_, "") => format!("«{t}»"),
        (_, a) => format!("«{t}», {}", cut(a, 60)),
    }
}

impl Executor {
    /// Ждать, пока не станет так, как просили. Человек сказал «стоп» — не ждём.
    fn until(&self, seconds: f64, f: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(seconds * self.patience);
        loop {
            if f() {
                return true;
            }
            if Instant::now() >= end || (self.stopped)() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }

    // -- музыка --------------------------------------------------------------------

    pub(crate) fn media(&self, a: &Action, op: &str, app: &str) -> Res<Outcome> {
        let os = &self.os;
        let Some(all) = os.players() else {
            // Система не рассказывает, что играет: остаётся клавиша, как на клавиатуре.
            if op == "what" {
                return Ok(no("На этом компьютере не видно, что играет."));
            }
            os.media(match op { "next" | "prev" => op, _ => "playpause" })?;
            return Ok(yes(if a.by == Origin::Model { "Нажата клавиша воспроизведения. Что играет, система не сообщает." } else { "" }));
        };
        let mine: Vec<Player> = all.iter().filter(|p| app.is_empty() || same_player(app, p)).cloned().collect();
        let playing: Vec<Player> = mine.iter().filter(|p| p.playing).cloned().collect();
        let state = |id: &str| os.players().unwrap_or_default().into_iter().find(|p| p.id == id);
        // Названная программа молчит, а другая играет: об этом стоит сказать, а не трогать чужое.
        let other = || all.iter().find(|p| p.playing).map_or("Сейчас ничего не играет.".to_string(), |p| format!("Сейчас играет {}: {}.", p.app, song(p)));
        let model = a.by == Origin::Model;
        let op = if op == "toggle" { if playing.is_empty() { "play" } else { "pause" } } else { op };
        Ok(match op {
            "what" => match playing.first() {
                Some(p) => yes(format!("Играет {} — {}.", song(p), p.app)),
                None => yes(other()),
            },
            "pause" => {
                if playing.is_empty() {
                    return Ok(yes(other()));
                }
                for p in &playing {
                    os.player(&p.id, "pause")?;
                }
                let quiet = |p: &Player| !state(&p.id).is_some_and(|x| x.playing);
                if !self.until(2.5, || playing.iter().all(quiet)) {
                    let loud: Vec<String> = playing.iter().filter(|p| !quiet(p)).map(|p| p.app.clone()).collect();
                    return Ok(no(format!("Не вышло поставить на паузу: {} всё ещё играет.", loud.join(", "))));
                }
                let names: Vec<String> = playing.iter().map(|p| p.app.clone()).collect();
                seen(if model || names.len() > 1 { format!("На паузе: {}.", names.join(", ")) } else { String::new() })
            }
            "next" | "prev" => {
                let Some(p) = playing.first().or(mine.first()) else { return Ok(no(other())) };
                os.player(&p.id, op)?;
                let changed = self.until(2.5, || state(&p.id).is_some_and(|x| x.title != p.title));
                let now = state(&p.id).unwrap_or_default();
                yes(if !model { String::new() } else if changed { format!("Играет {} — {}.", song(&now), now.app) } else { format!("{} получил команду, но название не сменилось.", p.app) })
            }
            _ => {
                if let Some(p) = playing.first() {
                    return Ok(yes(format!("Уже играет {} — {}.", song(p), p.app)));
                }
                let mut one = mine.first().cloned();
                if one.is_none() && !app.is_empty() {
                    // Программа закрыта: открываем и ждём, пока она сообщит, на чём остановились.
                    let Some(x) = os.find_app(app) else { return Ok(no(format!("Не нашёл программу «{app}»."))) };
                    os.launch(&x)?;
                    self.until(8.0, || os.players().unwrap_or_default().iter().any(|p| same_player(app, p)));
                    one = os.players().unwrap_or_default().into_iter().find(|p| same_player(app, p));
                    if one.is_none() {
                        return Ok(no(format!("{} открыт, но продолжать там нечего. Скажите, какую песню включить.", x.name)));
                    }
                }
                let Some(p) = one else { return Ok(no("Продолжать нечего: ни одна программа музыку не держит. Скажите, какую песню и где включить.")) };
                os.player(&p.id, "play")?;
                if !self.until(3.0, || state(&p.id).is_some_and(|x| x.playing)) {
                    return Ok(no(format!("{} не начал играть.", p.app)));
                }
                seen(if model { format!("Играет {} — {}.", song(&state(&p.id).unwrap_or_default()), p.app) } else { String::new() })
            }
        })
    }

    /// Найти песню по названию и включить именно её.
    pub(crate) fn play(&self, what: &str, app: &str) -> Res<Outcome> {
        let os = &self.os;
        let is_spotify = |s: &str| latin(s).starts_with("spotif") || PLAYERS.iter().any(|p| p.0 == norm(s) && p.1 == "spotify");
        let web = same_player(app, &Player { id: "browser".into(), ..Default::default() }) && !app.is_empty();
        let spotify = !web && (is_spotify(app) || (app.is_empty() && os.find_app("spotify").is_some()));
        if !spotify {
            if !app.is_empty() && !web {
                let Some(x) = os.find_app(app) else { return Ok(no(format!("Не нашёл программу «{app}»."))) };
                os.launch(&x)?;
                return Ok(yes(format!("Открываю {}. Найди в ней «{what}» и включи.", x.name)));
            }
            os.open_url(&format!("https://www.youtube.com/results?search_query={}", encode(&cut(what, 200))))?;
            return Ok(yes(format!("Открыт поиск «{what}» на YouTube. Нажми подходящее видео.")));
        }
        let before = os.players().unwrap_or_default();
        os.open_url(&format!("spotify:search:{}", encode(&cut(what, 200)).replace('+', "%20"))).map_err(|_| "Spotify не открылся.".to_string())?;
        let mut hit = None;
        let found = std::cell::RefCell::new(None);
        if self.until(9.0, || {
            let s = os.screen();
            if !s.app.to_lowercase().contains("spotify") && !s.title.to_lowercase().contains("spotify") {
                return false;
            }
            let e = play_button(&s.items, what).cloned();
            let ok = e.is_some();
            *found.borrow_mut() = e.map(|e| (s, e));
            ok
        }) {
            hit = found.into_inner();
        }
        let Some((screen, e)) = hit else {
            return Ok(if (self.stopped)() { halt("Остановился.") } else { no(format!("В Spotify открыт поиск «{what}», но кнопки включения этой песни не видно. Посмотри на экран и выбери сам.")) });
        };
        os.click(&screen, &e, false, false)?;
        let now = || os.players().unwrap_or_default().into_iter().find(|p| p.playing && same_player("spotify", p));
        if os.players().is_none() {
            return Ok(yes(format!("Нажато «{}».", cut(&e.name, 80))));
        }
        let right = |p: &Player| fits(what, &format!("{} {}", p.title, p.artist)) >= 0.5;
        if self.until(6.0, || now().is_some_and(|p| right(&p))) {
            return Ok(seen(format!("Играет {}.", song(&now().unwrap_or_default()))));
        }
        Ok(match now() {
            Some(p) if !before.contains(&p) => no(format!("Просили «{what}», а заиграло {}. Выбери на экране другую.", song(&p))),
            _ => no(format!("Нажато «{}», но песня не заиграла.", cut(&e.name, 80))),
        })
    }

    /// Закрыть программу по имени. Она сама спросит о несохранённом.
    pub(crate) fn close_app(&self, a: &Action, name: &str, loose: bool) -> Res<Outcome> {
        let os = &self.os;
        // «Выключи ютуб» — это про видео, а не про весь браузер с его вкладками.
        if loose && PLAYERS.iter().any(|p| p.0 == norm(name) && p.1 == "browser") {
            let there = os.players().unwrap_or_default().iter().any(|p| p.playing && same_player(name, p));
            return if there { self.media(a, "pause", name) } else { Ok(no(format!("В «{name}» сейчас ничего не играет."))) };
        }
        let Some(app) = os.find_app(name) else { return Ok(no(format!("Не нашёл программу «{name}»."))) };
        if app.window == 0 {
            // Быстрая команда могла ошибиться в имени: пусть просьбу разберёт модель.
            if a.by == Origin::User {
                return Ok(no(format!("{} не открыт.", app.name)));
            }
            return Ok(yes(format!("{} и так закрыт.", app.name)));
        }
        if let (Some(r), _) = self.allowed(a, &Context { target: app.name.clone(), ..Default::default() }) {
            return Ok(r);
        }
        os.close(app.window)?;
        if self.until(4.0, || os.find_app(name).is_none_or(|x| x.window == 0)) {
            return Ok(seen(format!("{} закрыт.", app.name)));
        }
        Ok(no(format!("{} не закрылся: возможно, спрашивает о несохранённом.", app.name)))
    }

    // -- переключатели ---------------------------------------------------------------

    pub(crate) fn set(&self, a: &Action, what: &'static str, value: &str) -> Res<Outcome> {
        let os = &self.os;
        let now = os.state(what);
        if value == "?" {
            return Ok(match now {
                Ok(s) => yes(system::tell(what, &s, false)),
                Err(e) => no(e),
            });
        }
        // Яркость «на десять больше» превращаем в точное число: так видно, получилось ли.
        let want = if what == "brightness" {
            match system::brightness(value, now.as_ref().ok().and_then(|n| n.parse().ok())) {
                Some(n) => n.to_string(),
                None => return Ok(no(now.err().unwrap_or_else(|| "Не получилось узнать яркость экрана.".into()))),
            }
        } else {
            value.to_string()
        };
        if now.as_deref() == Ok(want.as_str()) {
            return Ok(seen(system::tell(what, &want, true)));
        }
        if system::guarded(what) {
            if let Err(e) = &now {
                return Ok(no(e.clone()));
            }
            if !(self.control)() {
                return Ok(halt("Хорошо, настройки компьютера не трогаю."));
            }
        }
        if let (Some(r), _) = self.allowed(a, &Context::default()) {
            return Ok(r);
        }
        // Дальше может спросить сама система: мышь к её кнопке «Да» — не перехват управления.
        (self.hold)(true);
        let did = os.set(what, &want);
        let near = |s: &str| s == want || (what == "brightness" && s.parse::<i32>().ok().zip(want.parse::<i32>().ok()).is_some_and(|(a, b)| (a - b).abs() <= 3));
        let wait = match what { "antivirus" => 45.0, "firewall" => 8.0, _ => 5.0 };
        let done = did.is_ok() && self.until(wait, || os.state(what).is_ok_and(|s| near(&s)));
        (self.hold)(false);
        did?;
        Ok(if done {
            seen(system::tell(what, &want, false))
        } else if what == "antivirus" {
            no("Переключатель антивируса не сменился. Страница «Безопасность Windows» открыта: переключите «Защита в режиме реального времени» сами.")
        } else {
            no(format!("Не получилось: {}", system::tell(what, &os.state(what).unwrap_or_default(), false).to_lowercase()))
        })
    }

    /// Сверить часы. Команда своя и всегда одна, поэтому показывать её незачем: права администратора спросит сама система.
    pub(crate) fn clock(&self) -> Res<Outcome> {
        if !(self.control)() {
            return Ok(halt("Хорошо, настройки компьютера не трогаю."));
        }
        (self.hold)(true);
        let r = self.os.run(system::clock(), true);
        (self.hold)(false);
        let r = r?;
        if r.ok {
            let n = chrono::Local::now();
            return Ok(seen(format!("Часы сверены. Сейчас {}.", n.format("%H:%M"))));
        }
        log::warn!("часы не сверены: {}", cut(&r.out, 200));
        Ok(no("Не получилось сверить часы: сервер времени не ответил или система не разрешила."))
    }

    // -- системные команды --------------------------------------------------------------

    pub(crate) fn script(&self, a: &Action, about: &str, script: &str, admin: bool) -> Res<Outcome> {
        // Отказ защиты модель может исправить сама, а человека зря не спрашиваем.
        let verdict = safety::judge(a, &Context::default());
        if let Verdict::Deny { why, .. } = verdict {
            return Ok(no(why));
        }
        if !(self.control)() {
            return Ok(halt("Хорошо, системные команды не выполняю."));
        }
        if let Verdict::Confirm(what) = verdict {
            (self.detail)(script);
            let ok = (self.confirm)(&what);
            (self.detail)("");
            if !ok {
                return Ok(halt("Отменено."));
            }
        }
        log::info!("системная команда: {}{}", system::brief(script), if admin { " (администратор)" } else { "" });
        (self.hold)(true);
        let r = self.os.run(script, admin);
        (self.hold)(false);
        let r = r?;
        let out = tidy(&r.out);
        let looked = system::judge_here(script, admin) == system::Script::Read;
        Ok(match (r.ok, out.is_empty()) {
            (true, true) if looked => yes("Команда ничего не вывела: такого на этом компьютере, скорее всего, нет."),
            (true, true) => yes(format!("Выполнено без ошибок: {}", if about.is_empty() { "команда ничего не вывела" } else { about })),
            (true, false) => yes(out),
            (false, true) => no("Команда не выполнилась, причину система не назвала."),
            (false, false) => no(format!("Ошибка: {out}")),
        })
    }
}

/// Вывод команды для модели: без пустых строк и лишних пробелов, не длиннее нужного.
fn tidy(out: &str) -> String {
    let rows: Vec<String> = out.lines().map(|l| rx!(r"[ \t]{3,}").replace_all(l.trim_end(), "  ").into_owned()).filter(|l| !l.trim().is_empty()).collect();
    cut(&rows.join("\n"), 1800)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(id: &str, app: &str) -> Player {
        Player { id: id.into(), app: app.into(), ..Default::default() }
    }
    #[test]
    fn players_by_ear() {
        let spotify = p("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify");
        let (chrome, edge) = (p("Chrome", "Chrome"), p("MSEdge", "Edge"));
        for s in ["спотифай", "Spotify", "спотифае", "spotify", "споттифай"] {
            assert!(same_player(s, &spotify) && !same_player(s, &chrome), "{s}");
        }
        for s in ["ютуб", "браузере", "YouTube"] {
            assert!(same_player(s, &chrome) && same_player(s, &edge) && !same_player(s, &spotify), "{s}");
        }
        assert!(same_player("хром", &chrome) && !same_player("хром", &edge));
    }
    #[test]
    fn the_right_song_is_chosen() {
        let b = |n: &str| Element { name: n.into(), kind: "Button".into(), ..Default::default() };
        let items = [b("Поиск"), b("Включить трек «Спотифай» исполнителя снова не успел"), b("Включить альбом «Группа крови» исполнителя Кино"), b("Включить трек «Группа крови» исполнителя Кино"), b("Play Yesterday by The Beatles")];
        assert_eq!(play_button(&items, "Кино Группа крови").unwrap().name, items[3].name);
        assert_eq!(play_button(&items, "yesterday beatles").unwrap().name, items[4].name);
        assert!(play_button(&items, "Перемен").is_none());
    }
}
