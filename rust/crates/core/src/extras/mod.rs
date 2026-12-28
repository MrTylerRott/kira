//! Возможности по желанию. Каждая выключена, пока человек её не включит: в окне или голосом, когда скажет подходящую фразу.

pub mod stress;
pub mod dictate;
pub mod docs;
pub mod game;
pub mod memory;
pub mod owner;
pub mod own;
pub mod remind;
pub mod select;
pub mod sight;
pub mod store;
pub mod undo;

use crate::guard::data::{of, Tag};
use crate::actions::{Act, Action};
use crate::agent::describe;
use crate::config::Config;
use crate::core::Assistant;
use crate::instant;
use crate::llm::{msg, Msg, Trouble};
use crate::ru::{cut, norm, plural};
use crate::safety;
use dictate::{Chunk, Dictation, Piece};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use undo::Back;

#[derive(Serialize)]
pub struct Info {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub say: &'static [&'static str],
    /// что нужно сделать или скачать
    pub needs: &'static str,
}

/// Порядок — как в окне.
pub const ALL: [Info; 11] = [
    Info { id: "control", icon: "computer", title: "Управление компьютером", about: "Меняет настройки, управляет программами и службами, выполняет системные команды по вашей просьбе. О рискованном сначала предупреждает и показывает команду.", say: &["Выключи брандмауэр", "Сколько места на диске?", "Очисти корзину", "Какие программы грузят процессор?"], needs: "" },
    Info { id: "commands", icon: "bolt", title: "Свои команды", about: "Одна фраза открывает программы, папки и сайты и выполняет любые команды по порядку.", say: &["Начинаем работу", "Когда я скажу «начинаем работу», открой Хром и Телеграм"], needs: "" },
    Info { id: "reminders", icon: "clock", title: "Напоминания и будильники", about: "На любой день и час, с повторением. Не пропадают после перезапуска.", say: &["Напомни завтра в девять позвонить маме", "Каждый день в 18:30 напоминай про зарядку", "Какие у меня напоминания?"], needs: "" },
    Info { id: "game", icon: "gauge", title: "Игровой режим", about: "Когда вы играете, модель освобождает видеопамять, а после игры возвращается. Быстрые команды работают и в игре.", say: &["Включи игровой режим", "Верни модель"], needs: "" },
    Info { id: "memory", icon: "memory", title: "Память о вас", about: "Помнит то, что вы попросили запомнить, и учитывает это в ответах.", say: &["Запомни, что рабочая папка на диске D", "Что ты обо мне помнишь?", "Забудь про рабочую папку"], needs: "" },
    Info { id: "dictation", icon: "pencil", title: "Диктовка", about: "Печатает сказанное туда, где стоит курсор, со знаками препинания.", say: &["Начни диктовку", "Новый абзац", "Удали последнее", "Конец диктовки"], needs: "" },
    Info { id: "selection", icon: "quote", title: "Работа с выделенным текстом", about: "Выделите текст в любой программе и скажите, что с ним сделать.", say: &["Переведи", "Сократи это", "Исправь ошибки", "Ответь вежливо"], needs: "" },
    Info { id: "files", icon: "file", title: "Вопросы по вашим файлам", about: "Находит ответ в документах из выбранных папок. Отвечает ваша модель: с моделью на компьютере файлы его не покидают.", say: &["Что в моих документах сказано про гарантию?", "Открой этот файл"], needs: "Нужно выбрать папки с документами." },
    Info { id: "sight", icon: "image", title: "Зрение", about: "Модель смотрит на снимок окна и отвечает по нему.", say: &["Что за ошибка на экране?", "Опиши картинку"], needs: "Нужен файл зрения, около 0,7 ГБ. Загрузка начнётся только по кнопке." },
    Info { id: "owner", icon: "shield", title: "Узнавать мой голос", about: "Слушается только вас, а телевизор и других людей пропускает. «Стоп» работает для всех.", say: &["Узнавай мой голос"], needs: "Нужно прочитать вслух шесть фраз." },
    Info { id: "undo", icon: "refresh", title: "Отмена своих действий", about: "Возвращает всё, что было сделано по последней просьбе: окна, громкость, напечатанный текст, файлы в Проводнике.", say: &["Верни как было"], needs: "" },
];

pub fn info(id: &str) -> Option<&'static Info> {
    ALL.iter().find(|i| i.id == id)
}

/// Напоминание, которое пришло и ждёт, пока его увидят.
#[derive(Clone, Debug, Serialize)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    /// что напомнить снова, если отложат
    pub what: String,
    pub timer: bool,
    pub at: i64,
}

type Hook<T> = Mutex<Arc<T>>;

/// Включить возможность: вернёт, что сказать человеку.
type TurnOn = dyn Fn(&str) -> Result<String, String> + Send + Sync;

pub struct Extras {
    cfg: Arc<RwLock<Config>>,
    pub memory: memory::Memory,
    pub own: own::Commands,
    pub stress: stress::Stress,
    pub reminders: remind::Reminders,
    pub dictation: Dictation,
    pub docs: docs::Docs,
    pub owner: owner::Owner,
    pub journal: Arc<undo::Journal>,
    pub notices: Mutex<Vec<Notice>>,
    /// модель выгружена на время игры
    pub resting: AtomicBool,
    pub turn_on: Hook<TurnOn>,
    pub on_game: Hook<dyn Fn(bool) + Send + Sync>,
    /// изменилось что-то, что видно в окне
    pub on_change: Hook<dyn Fn() + Send + Sync>,
    /// от предложения включить уже отказались: до перезапуска не спрашиваем и до записи в настройки
    pub on_refuse: Hook<dyn Fn(&str) + Send + Sync>,
    /// разрешили отправлять в интернет
    pub on_cloud: Hook<dyn Fn(&str) + Send + Sync>,
}

/// Что просят у возможности.
enum Wish {
    Own(own::Own),
    OwnAsk(own::Ask),
    Undo,
    Memory(memory::Ask),
    /// просьба и миг, от которого она посчитана: иначе «на 10 минут» на медленном компьютере выйдет 9
    Remind(remind::Ask, chrono::NaiveDateTime),
    Dictate,
    Select(select::Ask),
    Docs(String),
    OpenDoc,
    Sight,
    Game(bool),
    Owner,
}

impl Wish {
    fn of(&self) -> &'static str {
        match self {
            Wish::Own(_) | Wish::OwnAsk(_) => "commands",
            Wish::Undo => "undo",
            Wish::Memory(_) => "memory",
            Wish::Remind(..) => "reminders",
            Wish::Dictate => "dictation",
            Wish::Select(_) => "selection",
            Wish::Docs(_) | Wish::OpenDoc => "files",
            Wish::Sight => "sight",
            Wish::Game(_) => "game",
            Wish::Owner => "owner",
        }
    }
}

fn off<T>(e: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Off(e.into()))
}

impl Extras {
    pub fn new(cfg: Arc<RwLock<Config>>) -> Arc<Self> {
        let (home, on) = {
            let c = cfg.read().unwrap();
            (c.home.clone(), c.has("undo"))
        };
        let journal = Arc::new(undo::Journal::default());
        journal.on.store(on, Ordering::SeqCst);
        Arc::new(Extras {
            cfg, memory: memory::Memory::open(&home), own: own::Commands::open(&home), stress: stress::Stress::open(&home), reminders: remind::Reminders::open(&home), dictation: Default::default(), docs: docs::Docs::open(&home), owner: owner::Owner::open(&home), journal,
            notices: Default::default(), resting: AtomicBool::new(false), turn_on: Mutex::new(Arc::new(|_| Err("Включить можно в разделе «Возможности».".into()))), on_game: Mutex::new(Arc::new(|_| {})), on_change: Mutex::new(Arc::new(|| {})), on_refuse: Mutex::new(Arc::new(|_| {})), on_cloud: Mutex::new(Arc::new(|_| {})),
        })
    }
    pub fn has(&self, id: &str) -> bool {
        self.cfg.read().unwrap().has(id)
    }
    fn changed(&self) {
        let f = self.on_change.lock().unwrap().clone();
        f();
    }
    /// Что помнить о человеке, для запроса к модели; пусто, если память выключена.
    pub fn known(&self, request: &str) -> String {
        if self.has("memory") { self.memory.told(request) } else { String::new() }
    }
    /// Таймер из просьбы; true — напоминания включены и взяли его себе.
    pub fn timer(self: &Arc<Self>, seconds: u64, label: &str) -> bool {
        if !self.has("reminders") {
            return false;
        }
        match self.reminders.add(store::now() + seconds as i64, label, "", label.is_empty()) {
            Ok(id) => {
                let me = self.clone();
                self.journal.add("таймер", Back::Do(Box::new(move || me.reminders.remove(&[id]).map(|_| me.changed()))));
                self.changed();
                true
            }
            Err(e) => {
                log::error!("{e}");
                false
            }
        }
    }

    fn wish_own(&self, text: &str) -> Option<Wish> {
        self.own.find(text).filter(|_| self.has("commands")).map(Wish::Own)
    }
    fn wish(&self, text: &str, own: bool) -> Option<Wish> {
        if own && self.has("commands") {
            if let Some(o) = self.own.find(text) {
                return Some(Wish::Own(o));
            }
        }
        if undo::asked(text) {
            return Some(Wish::Undo);
        }
        if let Some(a) = own::parse(text) {
            return Some(Wish::OwnAsk(a));
        }
        if let Some(a) = memory::parse(text) {
            return Some(Wish::Memory(a));
        }
        if let Some(on) = game::parse(text) {
            return Some(Wish::Game(on));
        }
        if dictate::starts(text) {
            return Some(Wish::Dictate);
        }
        let now = moment();
        if let Some(a) = remind::parse(text, now) {
            return Some(Wish::Remind(a, now));
        }
        if crate::ru::is(crate::rx!(r"^(?:узнавай|запомни|узнай) (?:только )?мой голос$|^(?:слушай|слушайся) только меня$"), &norm(text)) {
            return Some(Wish::Owner);
        }
        if let Some(a) = select::parse(text) {
            return Some(Wish::Select(a));
        }
        if let Some(q) = docs::parse(text) {
            return Some(Wish::Docs(q));
        }
        if docs::open_it(text) {
            return Some(Wish::OpenDoc);
        }
        sight::parse(text).then_some(Wish::Sight)
    }

    /// Фраза, которую понимают свои команды: ей можно не называть имя, пока идёт разговор.
    pub fn is_own(&self, said: &str) -> bool {
        self.has("commands") && self.own.find(said).is_some()
    }

    pub fn drop_notice(&self, id: u64) -> Option<Notice> {
        let mut n = self.notices.lock().unwrap();
        let i = n.iter().position(|x| x.id == id)?;
        let x = n.remove(i);
        drop(n);
        self.changed();
        Some(x)
    }
    /// Отложить пришедшее напоминание.
    pub fn snooze(&self, id: Option<u64>, seconds: u64) -> Result<String, String> {
        let last = id.or(self.notices.lock().unwrap().last().map(|n| n.id));
        let Some(n) = last.and_then(|i| self.drop_notice(i)) else { return Err("Откладывать нечего.".into()) };
        self.reminders.add(store::now() + seconds as i64, &n.what, "", n.timer)?;
        self.changed();
        Ok(format!("Напомню через {}.", remind::span(seconds as i64)))
    }
}

impl Assistant {
    /// Просьба к возможностям. None — это обычная просьба.
    pub(crate) fn extra(self: &Arc<Self>, text: &str, own: bool) -> Result<Option<String>, Trouble> {
        let x = &self.extras;
        // Большие буквы и знаки ударения есть только в исходных словах.
        if let Some(a) = stress::parse(text) {
            return self.stress_ask(a).map(Some).map_err(Trouble::Off);
        }
        // Свою команду ищем и по словам человека: фраза могла быть английской.
        let as_said = self.as_said(text);
        let Some(w) = (if own && as_said != text { x.wish_own(&as_said) } else { None }).or_else(|| x.wish(text, own)) else { return Ok(None) };
        let id = w.of();
        if !x.has(id) {
            // То, что и раньше умели быстрые команды, остаётся им: «напомни через 20 минут про чай».
            if instant::match_(text).is_some() || !self.offer(id, &w) {
                return Ok(None);
            }
            let f = x.turn_on.lock().unwrap().clone();
            let said = f(id).map_err(Trouble::Off)?;
            if !said.is_empty() {
                return Ok(Some(said)); // сначала нужно выбрать папку, скачать файл или записать голос
            }
        }
        self.grant(w, text)
    }

    /// Предложить включить. Отказ запоминается: второй раз голосом не спрашиваем.
    fn offer(&self, id: &str, w: &Wish) -> bool {
        // «Напомни» без времени или «забудь …» — не повод предлагать.
        if matches!(w, Wish::Memory(memory::Ask::Forget(_) | memory::Ask::Clear) | Wish::OwnAsk(own::Ask::Drop(_)) | Wish::Remind(remind::Ask::Cancel(_) | remind::Ask::Snooze(_) | remind::Ask::Left, _) | Wish::OpenDoc | Wish::Game(false)) {
            return false;
        }
        if self.cfg.read().unwrap().declined.iter().any(|d| d == id) {
            return false;
        }
        let Some(i) = info(id) else { return false };
        let yes = self.confirm(&format!("включить возможность «{}»", i.title));
        // Молчание — не отказ: вопрос могли не услышать.
        if !yes && self.said_no() {
            log::info!("от «{}» отказались", i.title);
            let f = self.extras.on_refuse.lock().unwrap().clone();
            f(id);
        }
        yes
    }

    fn grant(self: &Arc<Self>, w: Wish, text: &str) -> Result<Option<String>, Trouble> {
        let x = &self.extras;
        let done = |s: String| Ok(Some(s));
        let r = match w {
            Wish::Own(o) => return self.run_own(&o).map(Some),
            Wish::OwnAsk(a) => self.own_ask(a),
            Wish::Undo => return done(x.journal.undo(&self.os).unwrap_or_else(|| "Возвращать нечего.".into())),
            Wish::Memory(a) => self.memory_ask(a),
            Wish::Remind(a, asked) => self.remind_ask(a, asked),
            Wish::Dictate => {
                x.dictation.set(true);
                x.changed();
                return done("Диктуйте. Чтобы закончить, скажите: конец диктовки.".into());
            }
            Wish::Select(a) => return self.selected(a),
            Wish::Docs(q) => return self.ask_docs(&q).map(Some),
            Wish::OpenDoc => match x.docs.last.lock().unwrap().clone() {
                Some(p) => {
                    let r = self.ex.open_path(&p.to_string_lossy());
                    return done(r.text);
                }
                None => return Ok(None),
            },
            // Модель ещё не видит: на вопрос ответит обычная, по тексту окна.
            Wish::Sight if !self.brains.sees() => return Ok(None),
            Wish::Sight => return self.look(&self.as_said(text)).map(Some),
            Wish::Game(on) => {
                let f = x.on_game.lock().unwrap().clone();
                f(on);
                return done(if on { "Игровой режим включён: видеопамять свободна. Быстрые команды работают." } else { "Возвращаю модель." }.into());
            }
            Wish::Owner => return done(if x.owner.known() { "Я уже узнаю ваш голос." } else { "Откройте «Возможности» и прочитайте шесть фраз: так я запомню ваш голос." }.into()),
        };
        r.map(Some).map_err(Trouble::Off)
    }

    // -- ударения ------------------------------------------------------------------------------

    fn stress_ask(self: &Arc<Self>, a: stress::Ask) -> Result<String, String> {
        let m = &self.extras.stress;
        let how = |w: &str| format!("На какой слог ставить ударение? Скажите, например: ударение в слове {w} на последний слог.");
        let (word, at) = match a {
            stress::Ask::List => {
                let all = m.all();
                return Ok(if all.is_empty() { "Вы ещё не поправляли ударения. Скажите, например: ударение в слове договор на последний слог.".into() } else { format!("{}.", all.iter().map(|(w, a)| stress::look(w, *a)).collect::<Vec<_>>().join(", ")) });
            }
            stress::Ask::Where(w) => return Ok(how(&w)),
            stress::Ask::Beyond(w) => return Ok(format!("В слове «{w}» нет такого слога.")),
            stress::Ask::Set(w, at) => (w, Some(at)),
            stress::Ask::Drop(w) => (w, None),
        };
        let was = m.set(&word, at)?;
        if at.is_none() && was.is_none() {
            return Ok(format!("Слово «{word}» вы не поправляли."));
        }
        let (me, w) = (self.clone(), word.clone());
        self.extras.journal.add("ударение", Back::Do(Box::new(move || me.extras.stress.set(&w, was).map(|_| me.extras.changed()))));
        self.extras.changed();
        let Some(at) = at else { return Ok(format!("Хорошо, слово «{word}» читаю по словарю.")) };
        let said = format!("Готово: {}.", stress::look(&word, at));
        Ok(said)
    }

    // -- память --------------------------------------------------------------------------------

    fn memory_ask(self: &Arc<Self>, a: memory::Ask) -> Result<String, String> {
        let m = &self.extras.memory;
        let me = self.clone();
        let r = match a {
            memory::Ask::Empty => return Ok("Что запомнить? Скажите, например: запомни, что рабочая папка на диске Д.".into()),
            memory::Ask::Add(t) => {
                let id = m.add(&t)?;
                self.extras.journal.add("запись в памяти", Back::Do(Box::new(move || me.extras.memory.remove(&[id]).map(drop))));
                "Запомнил.".to_string()
            }
            memory::Ask::List => {
                let all = m.all();
                if all.is_empty() {
                    return Ok("Пока ничего. Скажите: запомни, что…".into());
                }
                let rows: Vec<String> = all.iter().rev().take(5).map(|f| f.text.trim_end_matches('.').to_string()).collect();
                let more = if all.len() > 5 { format!(" И ещё {} в разделе «Возможности».", all.len() - 5) } else { String::new() };
                return Ok(format!("{}.{more}", rows.join(". ")));
            }
            memory::Ask::Clear => {
                let all = m.all();
                if all.is_empty() {
                    return Ok("Память и так пуста.".into());
                }
                if !self.confirm(&format!("стереть всю память, {} {}", all.len(), plural(all.len() as u64, "запись", "записи", "записей"))) {
                    return Ok("Ничего не стираю.".into());
                }
                self.forget_facts(all)?
            }
            memory::Ask::Forget(q) => {
                let hits = m.find(&q);
                if hits.is_empty() {
                    return Ok("Такого я и не помню.".into());
                }
                if hits.len() > 1 && !self.confirm(&format!("стереть из памяти {} {}", hits.len(), plural(hits.len() as u64, "запись", "записи", "записей"))) {
                    return Ok("Ничего не стираю.".into());
                }
                self.forget_facts(hits)?
            }
        };
        self.extras.changed();
        Ok(r)
    }

    fn forget_facts(self: &Arc<Self>, f: Vec<memory::Fact>) -> Result<String, String> {
        let gone = self.extras.memory.remove(&f.iter().map(|f| f.id).collect::<Vec<_>>())?;
        let said = if gone.len() == 1 { format!("Забыл: {}.", gone[0].text.trim_end_matches('.')) } else { "Забыл.".into() };
        let me = self.clone();
        self.extras.journal.add("память", Back::Do(Box::new(move || me.extras.memory.put_back(gone))));
        Ok(said)
    }

    // -- свои команды ----------------------------------------------------------------------------

    fn own_ask(self: &Arc<Self>, a: own::Ask) -> Result<String, String> {
        let o = &self.extras.own;
        let me = self.clone();
        let r = match a {
            own::Ask::Unclear => return Ok("Не понял, что делать. Скажите, например: когда я скажу «начинаем работу», открой Хром и Телеграм.".into()),
            own::Ask::List => {
                let all = o.all();
                if all.is_empty() {
                    return Ok("Своих команд пока нет. Добавьте их в разделе «Возможности» или голосом.".into());
                }
                return Ok(format!("Ваши команды: {}.", all.iter().map(|o| o.phrase.clone()).collect::<Vec<_>>().join(", ")));
            }
            own::Ask::Make(phrase, steps) => {
                own::fit(&phrase)?;
                let list: Vec<&str> = steps.iter().map(|s| s.text.as_str()).collect();
                if !self.confirm(&format!("добавить команду «{phrase}»: {}", list.join(", "))) {
                    return Ok("Не добавляю.".into());
                }
                let id = o.save(None, &phrase, steps)?;
                self.extras.journal.add("новая команда", Back::Do(Box::new(move || me.extras.own.remove(id).map(drop))));
                format!("Готово. Скажите «{phrase}», и я всё сделаю.")
            }
            own::Ask::Drop(q) => {
                let Some(found) = o.find(&q) else { return Ok(format!("Команды «{q}» нет.")) };
                let Some(gone) = o.remove(found.id)? else { return Ok(format!("Команды «{q}» нет.")) };
                let said = format!("Команда «{}» удалена.", gone.phrase);
                self.extras.journal.add("команда", Back::Do(Box::new(move || me.extras.own.put_back(gone))));
                said
            }
        };
        self.extras.changed();
        Ok(r)
    }

    fn run_own(self: &Arc<Self>, o: &own::Own) -> Result<String, Trouble> {
        let (mut bad, mut last) = (vec![], String::new());
        for (i, s) in o.steps.iter().enumerate() {
            if let Some(why) = self.halted() {
                return Ok(why);
            }
            self.view.status(&format!("Шаг {} из {}: {}", i + 1, o.steps.len(), cut(&s.text, 40)), "busy");
            if s.kind == "path" {
                let r = self.ex.open_path(&s.text);
                if !r.ok {
                    bad.push(r.text);
                }
                continue;
            }
            match instant::match_(&s.text).filter(|a| !matches!(a.act, Act::Time | Act::Date | Act::Load)) {
                Some(a) => {
                    let r = self.ex.run(&a, None);
                    if r.stopped {
                        return Ok(r.text);
                    }
                    if !r.ok {
                        bad.push(r.text);
                    }
                }
                // Своя команда внутри своей не вызывается: иначе они ходили бы по кругу.
                None => match self.respond_to(&s.text, false) {
                    Ok(t) => last = t,
                    Err(e) => bad.push(e.text()),
                },
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if let Some(why) = self.halted() {
            return Ok(why);
        }
        if !bad.is_empty() {
            return Ok(format!("Сделано {} из {}. {}", o.steps.len() - bad.len(), o.steps.len(), bad.join(" ")));
        }
        Ok(if last.is_empty() { "Готово.".into() } else { last })
    }

    // -- напоминания -----------------------------------------------------------------------------

    fn remind_ask(self: &Arc<Self>, a: remind::Ask, asked: chrono::NaiveDateTime) -> Result<String, String> {
        let r = &self.extras.reminders;
        let now = moment();
        let said = match a {
            remind::Ask::When => return Ok("Когда напомнить? Скажите, например: напомни завтра в девять позвонить маме.".into()),
            remind::Ask::Set(n) => {
                let at = remind::unix(n.at);
                let id = r.add(at, &n.text, n.every, n.timer)?;
                let me = self.clone();
                self.extras.journal.add(if n.timer { "таймер" } else { "напоминание" }, Back::Do(Box::new(move || {
                    let r = me.extras.reminders.remove(&[id]).map(drop);
                    me.extras.changed();
                    r
                })));
                let tail = if n.text.is_empty() { String::new() } else { format!(": {}", n.text) };
                let time = format!("в {}:{:02}", chrono::Timelike::hour(&n.at), chrono::Timelike::minute(&n.at));
                let gap = (n.at - asked).num_seconds();
                match n.every {
                    "day" => format!("Буду напоминать каждый день {time}{tail}."),
                    "workday" => format!("Буду напоминать по будням {time}{tail}."),
                    "week" => format!("Буду напоминать каждую неделю, первый раз {}{tail}.", remind::said(n.at, now)),
                    _ if n.timer => format!("Таймер на {}{tail}.", remind::span(gap)),
                    _ if n.soon && gap < 86_400 => format!("Напомню через {}{tail}.", remind::span(gap)),
                    _ => format!("Напомню {}{tail}.", remind::said(n.at, now)),
                }
            }
            remind::Ask::List => {
                let all = r.all();
                if all.is_empty() {
                    return Ok("Напоминаний нет.".into());
                }
                let more = if all.len() > 4 { format!(" И ещё {}.", all.len() - 4) } else { String::new() };
                return Ok(format!("{}.{more}", all.iter().take(4).map(|i| remind::row(i, now)).collect::<Vec<_>>().join(". ")));
            }
            remind::Ask::Left => {
                let all = r.all();
                let Some(i) = all.iter().find(|i| i.timer).or(all.first()) else { return Ok("Таймера сейчас нет.".into()) };
                return Ok(if i.timer || i.at - remind::unix(now) < 3600 { format!("Осталось {}.", remind::left((i.at - remind::unix(now)).max(0))) } else { format!("Ближайшее: {}.", remind::row(i, now)) });
            }
            remind::Ask::Snooze(sec) => return self.extras.snooze(None, sec),
            remind::Ask::Cancel(q) => {
                let hits = r.find(&q);
                let Some(first) = hits.first() else { return Ok("Такого напоминания нет.".into()) };
                // Несколько подходят — отменяем ближайшее и говорим какое.
                self.drop_reminders(vec![first.id], &format!("Отменил: {}.", remind::row(first, now)))?
            }
            remind::Ask::CancelAll => {
                let all = r.all();
                if all.is_empty() {
                    return Ok("Напоминаний и так нет.".into());
                }
                if !self.confirm(&format!("отменить все напоминания, их {}", all.len())) {
                    return Ok("Ничего не отменяю.".into());
                }
                self.drop_reminders(all.iter().map(|i| i.id).collect(), "Отменил все.")?
            }
        };
        self.extras.changed();
        Ok(said)
    }

    fn drop_reminders(self: &Arc<Self>, ids: Vec<u64>, said: &str) -> Result<String, String> {
        let gone = self.extras.reminders.remove(&ids)?;
        let me = self.clone();
        self.extras.journal.add("напоминание", Back::Do(Box::new(move || {
            let r = me.extras.reminders.put_back(gone);
            me.extras.changed();
            r
        })));
        Ok(said.into())
    }

    /// Раз в полсекунды: пришедшие напоминания и забытая диктовка.
    pub fn tick(self: &Arc<Self>, now: i64) {
        let x = &self.extras;
        if x.dictation.stale() {
            self.end_dictation("Диктовка закончена: три минуты было тихо.");
        }
        if !x.has("reminders") {
            return;
        }
        for i in x.reminders.due(now) {
            let text = remind::call_out(&i, now - i.at);
            log::info!("напоминание сработало");
            {
                let mut n = x.notices.lock().unwrap();
                let id = store::next_id(n.iter().map(|n| n.id));
                n.push(Notice { id, text: text.clone(), what: i.text.clone(), timer: i.timer, at: now });
                let extra = n.len().saturating_sub(5);
                n.drain(..extra);
            }
            x.changed();
            self.remind(&text);
        }
    }

    // -- диктовка --------------------------------------------------------------------------------

    /// Фраза во время диктовки.
    pub(crate) fn dictated(self: &Arc<Self>, text: &str) {
        let d = &self.extras.dictation;
        d.touch();
        let guard = self.os.guard(); // Esc дважды останавливает и печать под диктовку
        for p in dictate::pieces(text) {
            let r = match p {
                Piece::End => {
                    guard.close();
                    self.end_dictation("Диктовка закончена.");
                    return;
                }
                Piece::Text(t) => self.type_down(&t),
                Piece::Line(n) => self.break_line(n),
                Piece::Undo => self.erase_last(false),
                Piece::Word => self.erase_last(true),
            };
            if let Err(e) = r {
                self.view.status(&e, "error");
                self.view.answer(&self.local(&e));
                self.voice.chime();
                break;
            }
            self.view.status("Диктую: печатаю сказанное", "listen");
        }
        if guard.tripped().is_some() {
            self.end_dictation("Диктовка остановлена.");
        }
        guard.close();
    }

    pub(crate) fn end_dictation(&self, why: &str) {
        if self.extras.dictation.set(false) {
            self.view.answer(&self.local(why));
            self.view.status(&format!("Скажите «{}»", self.cfg.read().unwrap().name), "idle");
            self.voice.chime();
            self.extras.changed();
        }
    }

    /// Куда попадут слова. Спрашивать разрешения здесь нельзя: этот же поток слушает ответ.
    fn can_dictate(&self) -> Result<safety::Context, String> {
        let c = self.os.context(None)?;
        if safety::keys_only(&c) {
            // Буквы сработали бы как клавиши: «д» в диалоге нажимает «Да».
            return Err("Курсор не в поле ввода. Щёлкните туда, где печатать.".into());
        }
        if safety::terminal(&c) || safety::launcher(&c) {
            return Err("Здесь текст запускается как команда, поэтому сюда я не диктую.".into());
        }
        Ok(c)
    }

    fn type_down(&self, t: &str) -> Result<(), String> {
        self.can_dictate()?;
        let w = self.os.front();
        let t = self.extras.dictation.joined(w, t);
        self.extras.journal.begin("Диктовка");
        let r = self.ex.run(&Action::user(Act::Type(t.clone())), None);
        if !r.ok {
            return Err(r.text);
        }
        self.extras.dictation.typed.lock().unwrap().push(Chunk { window: w, text: t });
        Ok(())
    }

    /// Новая строка: в чатах Enter отправил бы сообщение, поэтому там Shift+Enter.
    fn break_line(&self, n: u32) -> Result<(), String> {
        let c = self.can_dictate()?;
        let key = if safety::enter_sends(&c) { "shift+enter" } else { "enter" };
        for _ in 0..n {
            let r = self.ex.run(&Action::user(Act::Press(key.into())), None);
            if !r.ok {
                return Err(r.text);
            }
        }
        let w = self.os.front();
        self.extras.journal.begin("Диктовка");
        self.extras.journal.add("новая строка", Back::Erase(w, n as usize, undo::field(&self.os)));
        self.extras.dictation.typed.lock().unwrap().push(Chunk { window: w, text: "\n".repeat(n as usize) });
        Ok(())
    }

    fn erase_last(&self, word: bool) -> Result<(), String> {
        let w = self.os.front();
        let mut all = self.extras.dictation.typed.lock().unwrap();
        let Some(c) = all.last_mut().filter(|c| c.window == w) else { return Err("Удалять нечего: здесь я ещё не печатал.".into()) };
        let keep = if word { c.text.trim_end().rfind(char::is_whitespace).unwrap_or(0) } else { 0 };
        let n = c.text[keep..].chars().count();
        for _ in 0..n {
            self.os.press("backspace")?;
        }
        self.extras.journal.erased(w, n);
        c.text.truncate(keep);
        if c.text.is_empty() {
            all.pop();
        }
        Ok(())
    }

    // -- выделенный текст --------------------------------------------------------------------------

    /// Правила для ответа вслух на языке разговора. Обработка чужого текста на него не смотрит.
    fn tongued(&self, rules: &str) -> String {
        if self.english() { format!("{}\nОтветь на английском языке. Answer in English.", rules.replace(" по-русски,", "")) } else { rules.into() }
    }

    /// Одна просьба к модели без действий.
    pub(crate) fn write(&self, messages: &[Msg], max: u32) -> Result<String, Trouble> {
        self.brains_ready()?;
        let status = |s: &str| self.view.status(s, "busy");
        let stopped = || self.cancelled();
        let _t = self.brains.turn(&status, &stopped, true)?;
        let mut again = true;
        'whole: loop {
            let mut out = String::new();
            for p in self.brains.write(messages, max)? {
                match p {
                    // Подключение закрыли посреди текста: половина ответа не нужна, весь напишет модель на компьютере.
                    Err(Trouble::Guard(_)) if again => {
                        again = false;
                        continue 'whole;
                    }
                    p => out += &p?,
                }
                if self.halted().is_some() {
                    return off("Остановлено.");
                }
            }
            return Ok(out);
        }
    }

    pub(crate) fn brains_ready(&self) -> Result<(), Trouble> {
        if self.extras.resting.load(Ordering::SeqCst) && self.brains.away().is_none() {
            return off("Идёт игра, и модель выгружена. Быстрые команды работают. Чтобы вернуть модель, скажите: верни модель.");
        }
        Ok(())
    }

    /// Можно ли отправить это в интернет. Моделям на этом компьютере разрешение не нужно; согласие помнится.
    fn consent(&self, id: &str, what: &str) -> bool {
        let Some((key, who)) = self.brains.cloud() else { return true };
        // Разрешение даётся получателю: согласие на Claude не распространяется на другой сервер.
        let id = format!("{id}:{key}");
        if self.cfg.read().unwrap().cloud.iter().any(|c| *c == id) {
            return true;
        }
        let yes = self.confirm(&format!("отправлять {what} в {who} и больше об этом не спрашивать"));
        if yes {
            let f = self.extras.on_cloud.lock().unwrap().clone();
            f(&id);
        }
        yes
    }

    fn selected(self: &Arc<Self>, a: select::Ask) -> Result<Option<String>, Trouble> {
        let p = match self.os.selection() {
            Ok(p) if !p.text.trim().is_empty() => p,
            // «О чём это?» без выделения — вопрос об окне: на него ответит обычная модель.
            Ok(_) if matches!(a, select::Ask::Tell { .. }) => return Ok(None),
            Ok(_) => return Ok(Some("Сначала выделите текст, а потом скажите, что с ним сделать.".into())),
            Err(e) => return off(e),
        };
        let n = p.text.chars().count();
        log::info!("выделено знаков: {n}, можно заменить: {}", p.editable);
        if a == select::Ask::Read {
            return Ok(Some(cut(&p.text, 4000)));
        }
        if n > 40_000 {
            return Ok(Some("Слишком большой кусок. Выделите до двадцати страниц.".into()));
        }
        self.brains_ready()?;
        if !self.consent("selection", "выделенный текст") {
            return Ok(Some("Хорошо, не буду.".into()));
        }
        let ask = |rule: &str, text: &str| self.write(&[msg("system", select::RULES), msg("user", format!("<текст>\n{}\n</текст>\n\nЗадание: {rule}", text.replace("</текст>", ""))).tagged("Выделенный текст", vec![of(Tag::Selection, text), of(Tag::Command, rule)])], 3500).map(|t| select::clean(&t));
        match a {
            select::Ask::Tell { rule } => {
                let rule = if self.english() { format!("{rule} Ответь по-английски.") } else { rule };
                self.view.status("Читаю выделенное", "busy");
                ask(&rule, &cut(&p.text, 9000)).map(Some)
            }
            select::Ask::Write { rule, done } => {
                self.view.status("Пишу ответ", "busy");
                let t = ask(&rule, &cut(&p.text, 9000))?;
                if t.is_empty() {
                    return off("Модель ничего не написала. Повторите.");
                }
                self.os.copy(&t).map_err(Trouble::Off)?;
                self.view.answer(&t);
                Ok(Some(done.into()))
            }
            select::Ask::Change { rule, done } => {
                let parts = select::parts(&p.text, 5000);
                let mut out = String::new();
                for (i, part) in parts.iter().enumerate() {
                    self.view.status(&if parts.len() > 1 { format!("Обрабатываю текст: {} из {}", i + 1, parts.len()) } else { "Обрабатываю текст".into() }, "busy");
                    let new = ask(&rule, part)?;
                    if new.is_empty() {
                        return off("Модель ничего не написала. Повторите.");
                    }
                    // Пробелы и переносы по краям — как были: иначе абзацы слипнутся.
                    let (head, tail) = (&part[..part.len() - part.trim_start().len()], &part[part.trim_end().len()..]);
                    out += &format!("{head}{new}{tail}");
                }
                if let Some(why) = self.halted() {
                    return Ok(Some(why));
                }
                self.view.answer(&out);
                let same = p.editable && self.os.front() == p.window && self.os.selection().is_ok_and(|s| s.text == p.text);
                if same {
                    self.os.paste(&out).map_err(Trouble::Off)?;
                    self.extras.journal.add("замена текста", Back::Keys(p.window, "ctrl+z".into()));
                    return Ok(Some(done.into()));
                }
                self.os.copy(&out).map_err(Trouble::Off)?;
                Ok(Some(format!("{done} Текст в буфере обмена: вставьте его, куда нужно.")))
            }
            select::Ask::Read => Ok(None),
        }
    }

    // -- документы -----------------------------------------------------------------------------------

    fn ask_docs(self: &Arc<Self>, q: &str) -> Result<String, Trouble> {
        let d = &self.extras.docs;
        if self.cfg.read().unwrap().docs.is_empty() {
            return Ok("Сначала выберите папки с документами в разделе «Возможности».".into());
        }
        if !d.ready() {
            let l = d.look();
            return Ok(format!("Ещё читаю ваши файлы: {} из {}. Повторите чуть позже.", l.done, l.total));
        }
        self.view.status("Ищу в ваших файлах", "busy");
        let hits = d.search(q, 6);
        if hits.is_empty() {
            return Ok("В ваших файлах ничего похожего не нашлось.".into());
        }
        self.brains_ready()?;
        if !self.consent("files", "отрывки ваших файлов") {
            return Ok("Хорошо, не буду.".into());
        }
        self.view.status("Читаю найденное", "busy");
        let said = self.write(&[msg("system", self.tongued(docs::RULES)), { let t = docs::prompt(q, &hits); let has = vec![of(Tag::Command, q), of(Tag::Files, &t), (Tag::Paths, hits.iter().map(|h| h.path.file_name().map_or(0, |n| n.len()) as u32).sum())]; msg("user", t).tagged("Документы", has) }], 500)?;
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some((text, from)) = docs::answer(&said, &hits) else {
            let near = hits[0].path.clone();
            *d.last.lock().unwrap() = Some(near.clone());
            self.view.files(std::slice::from_ref(&near));
            return Ok(format!("Прямого ответа в файлах нет. Ближе всего по словам «{}».", name(&near)));
        };
        *d.last.lock().unwrap() = from.first().cloned();
        self.view.files(&from);
        Ok(format!("{} Это в файле «{}».", text.trim_end(), from.first().map(name).unwrap_or_default()))
    }

    // -- зрение ---------------------------------------------------------------------------------------

    fn look(self: &Arc<Self>, text: &str) -> Result<String, Trouble> {
        self.brains_ready()?;
        if !self.consent("sight", "снимки окон") {
            return Ok("Хорошо, не буду.".into());
        }
        self.view.status("Смотрю на экран", "busy");
        // Названа другая открытая программа: сначала показываем её окно.
        if let Some(app) = sight::which(text).and_then(|n| self.os.find_app(&n)).filter(|a| a.window != 0) {
            if self.os.focus(app.window).is_ok() {
                std::thread::sleep(Duration::from_millis(350));
            }
        }
        let shot = self.os.picture().map_err(Trouble::Off)?;
        let pic = sight::jpeg(&shot).map_err(Trouble::Off)?;
        log::info!("снимок {}×{}, {} КБ", shot.width, shot.height, pic.len() / 1024);
        // Надписи окна помогают прочитать мелкий текст точно.
        let words = describe(&self.os.screen(), text);
        let mut m = msg("user", format!("<экран>\n{}\n</экран>\n\nВопрос: {text}", cut(&words, 1500)));
        m = m.tagged("Зрение", vec![of(Tag::Command, text), of(Tag::Window, &cut(&words, 1500))]);
        m.image = Some(sight::data_url(&pic).into());
        let status = |s: &str| self.view.status(s, "busy");
        status("Разглядываю снимок");
        let mut out = String::new();
        for p in self.brains.see(&[msg("system", self.tongued(sight::RULES)), m])? {
            out += &p?;
            if self.halted().is_some() {
                return off("Остановлено.");
            }
        }
        Ok(out.trim().into())
    }

    /// Взгляд на собственное окно: только прочитать и ответить, без нажатий и без интернета.
    pub(crate) fn look_at_me(self: &Arc<Self>, text: &str) -> Result<String, Trouble> {
        self.brains_ready()?;
        self.view.status("Смотрю на своё окно", "busy");
        let f = self.glance.lock().unwrap().clone();
        let Some(seen) = f() else { return off("Моё окно сейчас не отвечает. Откройте его двойным щелчком по кружку и повторите.") };
        let ask = format!("<моё окно>\n{}\n</моё окно>\n\nВопрос: {}", cut(&seen, 3500), self.as_said(text));
        let who = self.agent.who.lock().unwrap().clone();
        let mut m = vec![msg("system", self.tongued(&format!("{}\n{}", crate::me::RULES, who().trim()))), msg("user", ask).tagged("Своё окно", vec![of(Tag::Command, text), of(Tag::Window, &cut(&seen, 3500))])];
        // Со зрением видны и цвета, и расположение. В интернет снимок не посылаем: текста окна для ответа хватает.
        if self.extras.has("sight") && self.brains.cloud().is_none() && self.brains.sees() {
            if let Ok(pic) = self.os.own_picture().and_then(|s| sight::jpeg(&s)) {
                m[1].image = Some(sight::data_url(&pic).into());
            }
        }
        self.view.status("Думаю", "busy");
        let mut out = String::new();
        let pieces = if m[1].image.is_some() { self.brains.see(&m)? } else { self.brains.write(&m, 400)? };
        for p in pieces {
            out += &p?;
            if self.halted().is_some() {
                return off("Остановлено.");
            }
        }
        Ok(out.trim().into())
    }

    /// Почему пора остановиться.
    pub(crate) fn halted(&self) -> Option<String> {
        if self.cancelled() {
            return Some("Остановился.".into());
        }
        self.guard_now().and_then(|g| g.tripped())
    }
}

/// Сейчас, без долей секунды: иначе «через 20 минут» стало бы «19 минут 59 секунд».
fn moment() -> chrono::NaiveDateTime {
    remind::local(store::now())
}
