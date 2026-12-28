//! Диалог: имя-активатор, подтверждения, остановка, быстрые команды и модель.

use crate::actions::{Act, Origin};
use crate::agent::{Agent, End, Reply, Stream, Talk};
use crate::brains::{wants_hard, Brains};
use crate::config::Config;
use crate::executor::Executor;
use crate::extras::{dictate, undo, Extras};
use crate::instant;
use crate::llm::Trouble;
use crate::misses::{self, Misses, Turn};
use crate::ru::{caps, cut, feminine, latin, norm, ratio};
use crate::rx;
use crate::screen::{Desktop, Guard};
use crate::switch;
use crate::window::{self, How, Own};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

pub trait Voice: Send + Sync {
    fn say(&self, text: &str);
    fn hush(&self);
    fn busy(&self) -> bool;
    fn chime(&self);
    /// на каком языке идёт разговор: true — на английском
    fn tongue(&self, _english: bool) {}
}

/// state: idle | listen | busy | ask | error
pub trait View: Send + Sync {
    fn status(&self, text: &str, state: &str);
    fn heard(&self, text: &str);
    fn answer(&self, text: &str);
    fn ask(&self, question: Option<&str>);
    /// файлы, на которые опирается следующий ответ
    fn files(&self, _paths: &[std::path::PathBuf]) {}
    /// текст ответа поверх окон; пусто — убрать
    fn caption(&self, _text: &str) {}
    /// сама системная команда рядом с вопросом; пусто — убрать
    fn detail(&self, _text: &str) {}
    /// забыть показанный разговор
    fn clear(&self) {}
}

const PAUSE: f64 = 0.55; // тишина, по которой видно, что фраза закончилась
const THINKING: f64 = 3.0; // пауза не длиннее этой — та же просьба
const WAIT_AFTER_NAME: f64 = 15.0;
const FILLERS: [&str; 17] = ["эй", "ну", "так", "слушай", "ок", "окей", "привет", "э", "эм", "hey", "hi", "hello", "ok", "okay", "so", "well", "um"];
const NOT_NAMES: [&str; 23] = [
    "как", "кто", "что", "где", "меня", "тебя", "себя", "нас", "вас", "его", "она", "они", "оно", "это", "мое", "твое", "другое",
    "новое", "имя", "никак", "потом", "сейчас", "",
];

/// «Тебя зовут как?» — не просьба назваться «Как»; «Отмена» именем быть не может.
pub fn can_be_name(w: &str) -> bool {
    !NOT_NAMES.contains(&w) && !FILLERS.contains(&w) && !instant::stop(w) && !instant::shush(w) && !instant::yes(w) && !instant::no(w) && !instant::bye(w)
}

/// Одно ли это имя на слух. Короткое имя прощает только гласную, которую в речи не отличить:
/// «Кера», «Киро» — это «Кира», а «Ира», «Кура» и «Кирилл» — нет.
fn alike(said: &str, want: &str) -> bool {
    let sound = |c: char| match c {
        'е' | 'и' | 'ы' | 'э' => 'и',
        'о' | 'а' | 'я' => 'а',
        _ => c,
    };
    let same = |a: &str, b: &str| a.chars().map(sound).eq(b.chars().map(sound));
    // Английское написание того же имени: «Kyra», «Keira», «Cira».
    let ear = |w: &str| {
        let mut out: Vec<char> = w.chars().map(|c| match c { 'c' | 'q' => 'k', 'e' | 'y' => 'i', 'o' => 'a', c => c }).collect();
        out.dedup();
        out
    };
    if want.chars().count() >= 4 && said.is_ascii() && ear(said) == ear(&latin(want)) {
        return true;
    }
    want.chars().count() >= 4 && said.chars().next() == want.chars().next() && same(said, want)
}

/// Фраза без имени в начале; None, если обращаются не к помощнику.
pub fn strip_name(text: &str, name: &str) -> Option<String> {
    let want = norm(name);
    let len = want.chars().count();
    let r = if name.contains('-') { rx!(r"[\w-]+") } else { rx!(r"\w+") };
    let found: Vec<(&str, usize)> = r.find_iter(text).flatten().take(4).map(|m| (m.as_str(), m.end())).collect();
    let named = |said: &str, least: usize, close: f64| {
        let said = norm(said);
        // Распознаватель знает и английский: «Assistant».
        said == want || latin(&said) == latin(&want) || alike(&said, &want) || (len >= least && ratio(&said, &want).max(ratio(&latin(&said), &latin(&want))) >= close)
    };
    // «Кир, открой…» — так зовут Киру в разговоре. Без запятой это может быть другое слово: «Мир» и «Мира».
    let short = |w: &str, end: usize| len >= 4 && want.ends_with(['а', 'я']) && text[end..].starts_with([',', '!']) && norm(w) == cut(&want, len - 1);
    // «Hey Kira» на слух бывает одним словом: «Haikira». После приветствия имя должно совпасть целиком.
    let glued = |w: &str| {
        let w = norm(w);
        ["hey", "hay", "hai", "hi", "ok", "okay", "хей", "хай", "эй", "окей"].iter().filter_map(|h| w.strip_prefix(h)).any(|r| r == want || latin(r) == latin(&want) || alike(r, &want))
    };
    let rest = |end: usize| text[end..].trim_start_matches([' ', ',', '.', '!', '?', ':', ';', '-', '\n', '\t']).trim_end().to_string();
    for (i, (w, end)) in found.iter().enumerate() {
        if named(w, 5, if i > 0 { 0.9 } else { 0.8 }) || short(w, *end) || glued(w) {
            return Some(rest(*end)); // после «ну» строже: «ну помощи» — не «Помощник»
        }
        // «ас систент», «а систент». Короткое имя так не ищем, а начало должно совпасть:
        // «а лиса» — не «Алиса», «а помощник» — не обращение.
        if w.chars().count() <= 2 && len >= 7 && i + 1 < found.len() {
            let joined = norm(&format!("{w}{}", found[i + 1].0));
            if cut(&latin(&joined), 2) == cut(&latin(&want), 2) && named(&joined, 7, 0.8) {
                return Some(rest(found[i + 1].1));
            }
        }
        if !FILLERS.contains(&norm(w).as_str()) || i == 2 {
            return None;
        }
    }
    None
}

/// Вопрос вслух. Слов остановки в нём нет: микрофон слышит колонки.
pub fn question(what: &str) -> String {
    let mut c = what.chars();
    let first: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}? Скажите: подтверждаю.", c.as_str())
}

struct Talking {
    /// до этого момента можно говорить без имени
    open_until: Option<Instant>,
    /// что выполняется сейчас
    request: String,
    ended: Instant,
    steps: usize,
    began: Instant,
    /// сколько раз просьбу договаривали
    joins: u32,
    /// просьбу прервало её же продолжение
    more: bool,
    /// просьба, сказанная, пока выполнялась предыдущая
    next: Option<String>,
    guard: Option<Arc<dyn Guard>>,
    last_answer: String,
}

type Named = Arc<dyn Fn(&str) + Send + Sync>;
type Hook<T> = Mutex<Arc<T>>;
/// Сменить модель: что сказать, причина отказа или None — это была не просьба о модели.
type Switch = dyn Fn(&switch::Ask) -> Option<Result<String, String>> + Send + Sync;

pub struct Assistant {
    pub(crate) cfg: Arc<RwLock<Config>>,
    pub(crate) os: Arc<dyn Desktop>,
    pub(crate) voice: Arc<dyn Voice>,
    pub(crate) view: Arc<dyn View>,
    pub brains: Arc<Brains>,
    pub ex: Arc<Executor>,
    pub extras: Arc<Extras>,
    pub agent: Agent,
    busy: AtomicBool,
    cancel: AtomicBool,
    asked: AtomicBool,
    answer: Mutex<Option<bool>>,
    replied: Condvar,
    st: Mutex<Talking>,
    chime: AtomicU64,
    /// человек уже говорит дальше
    pub talking: Mutex<Arc<dyn Fn() -> bool + Send + Sync>>,
    pub on_name: Mutex<Named>,
    /// что сейчас написано в окне самой программы
    pub glance: Mutex<Arc<dyn Fn() -> Option<String> + Send + Sync>>,
    /// «Я Кира, работаю на …»
    pub about: Mutex<Arc<dyn Fn() -> String + Send + Sync>>,
    /// просьба сказана голосом, а не набрана в окне
    spoken: AtomicBool,
    /// показать, спрятать и расспросить собственное окно
    pub frame: Hook<dyn Fn(Own) -> bool + Send + Sync>,
    /// просьба о защите подключений
    pub on_guard: Hook<dyn Fn(crate::guard::voice::Say) -> Result<String, String> + Send + Sync>,
    pub on_model: Hook<Switch>,
    /// отвечать вслух или текстом: вернёт, что сказать
    pub on_how: Hook<dyn Fn(How) -> String + Send + Sync>,
    /// сменить язык разговора по просьбе: auto, ru, en
    pub on_tongue: Hook<dyn Fn(&str) + Send + Sync>,
    /// сейчас говорим по-английски
    english: Arc<AtomicBool>,
    /// последняя просьба целиком: на случай «ты сделала не то»
    turn: Mutex<Turn>,
    pub misses: Misses,
    /// ждём, пока объяснят, что нужно было сделать
    fix: Mutex<Option<Instant>>,
    /// разговор только что очистили: ответ об этом в него не пишем
    wiped: AtomicBool,
}

impl Assistant {
    pub fn new(cfg: Arc<RwLock<Config>>, os: Arc<dyn Desktop>, voice: Arc<dyn Voice>, view: Arc<dyn View>, brains: Arc<Brains>) -> Arc<Self> {
        Arc::new_cyclic(|me: &std::sync::Weak<Assistant>| {
            let (a, b) = (me.clone(), me.clone());
            let home = cfg.read().unwrap().home.clone();
            let extras = Extras::new(cfg.clone());
            let mut ex = Executor::new(os.clone(), Arc::new(move |w| a.upgrade().is_some_and(|x| x.confirm(w))), Arc::new(move |t| if let Some(x) = b.upgrade() { x.remind(t) }));
            ex.journal = extras.journal.clone();
            let x = extras.clone();
            ex.timer = Arc::new(move |sec, label| x.timer(sec, label));
            let o = me.clone();
            ex.own = Arc::new(move |what, open| o.upgrade().is_some_and(|x| window::is_me(what, &x.name()) && (!open || x.frame(Own::Show))));
            let c = me.clone();
            ex.control = Arc::new(move || c.upgrade().is_some_and(|x| x.may_control()));
            let h = me.clone();
            ex.hold = Arc::new(move |on| if let Some(g) = h.upgrade().and_then(|x| x.guard_now()) {
                if on { g.pause() } else { g.resume() }
            });
            let v = view.clone();
            ex.detail = Arc::new(move |t| v.detail(t));
            let s = me.clone();
            ex.stopped = Arc::new(move || s.upgrade().is_some_and(|x| x.cancelled()));
            let ex = Arc::new(ex);
            let mut agent = Agent::new(os.clone(), ex.clone());
            let x = extras.clone();
            agent.known = Arc::new(move |request| x.known(request));
            let c = cfg.clone();
            agent.she = Arc::new(move || c.read().unwrap().she());
            let english = Arc::new(AtomicBool::new(cfg.read().unwrap().talk_lang == "en"));
            let e = english.clone();
            agent.english = Arc::new(move || e.load(Ordering::SeqCst));
            let h = me.clone();
            *brains.hold.lock().unwrap() = Arc::new(move || h.upgrade().is_some_and(|x| x.in_talk()));
            let old = Instant::now() - Duration::from_secs(1);
            Assistant {
                cfg, os, voice, view, brains, ex, extras, agent, busy: AtomicBool::new(false), cancel: AtomicBool::new(false), asked: AtomicBool::new(false), answer: Mutex::new(None), replied: Condvar::new(),
                st: Mutex::new(Talking { open_until: None, request: String::new(), ended: old, steps: 0, began: old, joins: 0, more: false, next: None, guard: None, last_answer: String::new() }),
                chime: AtomicU64::new(0), talking: Mutex::new(Arc::new(|| false)), on_name: Mutex::new(Arc::new(|_| {})), glance: Mutex::new(Arc::new(|| None)), about: Mutex::new(Arc::new(String::new)), spoken: AtomicBool::new(false),
                frame: Mutex::new(Arc::new(|_| false)), on_model: Mutex::new(Arc::new(|_| None)), on_guard: Mutex::new(Arc::new(|_| Err("Защита подключений недоступна.".into()))), on_how: Mutex::new(Arc::new(|_| String::new())), on_tongue: Mutex::new(Arc::new(|_| {})), english, wiped: AtomicBool::new(false), turn: Default::default(), misses: Misses::open(&home), fix: Default::default(),
            }
        })
    }

    pub fn english(&self) -> bool {
        self.english.load(Ordering::SeqCst)
    }
    /// Говорить дальше на этом языке.
    pub fn speak_in(&self, english: bool) {
        self.english.store(english, Ordering::SeqCst);
        self.voice.tongue(english);
    }
    /// На каком языке отвечать на эту фразу: как выбрано в настройках или как обратились.
    fn tune(&self, text: &str) {
        let how = self.cfg.read().unwrap().talk_lang.clone();
        self.speak_in(match how.as_str() {
            "ru" => false,
            "en" => true,
            _ => crate::lang::english(text).unwrap_or(self.english()),
        });
    }
    /// Готовая фраза программы на языке разговора.
    pub fn local(&self, text: &str) -> String {
        if self.english() { crate::lang::en(text) } else { text.into() }
    }
    /// Просьба своими словами человека: грамматикам её передают переведённой, а модели нужна как сказана.
    pub(crate) fn as_said(&self, text: &str) -> String {
        let r = self.st.lock().unwrap().request.clone();
        if crate::en::to_ru(&r).as_deref() == Some(text) { r } else { text.into() }
    }

    fn name(&self) -> String {
        self.cfg.read().unwrap().name.clone()
    }
    pub(crate) fn show_page(&self, page: &'static str) {
        self.frame(Own::Page(page));
    }
    fn frame(&self, what: Own) -> bool {
        let f = self.frame.lock().unwrap().clone();
        f(what)
    }
    /// Её окно сейчас перед человеком.
    pub fn in_front(&self) -> bool {
        self.os.own_front() || self.frame(Own::Front)
    }
    /// Последнюю просьбу сказали голосом.
    pub fn by_voice(&self) -> bool {
        self.spoken.load(Ordering::SeqCst)
    }
    fn follow(&self) -> f64 {
        self.cfg.read().unwrap().follow_up
    }
    /// Сколько ждать ответа без имени: после вопроса — дольше, человеку нужно подумать.
    fn room(&self, answer: &str) -> f64 {
        if answer.trim_end().ends_with('?') { self.follow().max(WAIT_AFTER_NAME) } else { self.follow() }
    }
    /// Разрешено ли управлять компьютером. Ещё не разрешали — спрашиваем; отказ действует только на эту просьбу.
    fn may_control(&self) -> bool {
        if self.extras.has("control") {
            return true;
        }
        if !self.confirm("разрешить мне управлять компьютером: менять его настройки и выполнять системные команды") {
            return false;
        }
        let f = self.extras.turn_on.lock().unwrap().clone();
        match f("control") {
            Ok(_) => true,
            Err(e) => {
                log::warn!("управление компьютером не включилось: {e}");
                false
            }
        }
    }
    /// Есть ли последняя просьба, про которую ещё не сказали «не то».
    pub fn missable(&self) -> bool {
        !self.turn.lock().unwrap().said.is_empty()
    }
    /// «Ты сделала не то»: запомнить последнюю просьбу на этом компьютере.
    pub fn miss(&self) -> Result<String, String> {
        let mut t = std::mem::take(&mut *self.turn.lock().unwrap());
        if t.said.is_empty() {
            return Err("Не вижу просьбы, о которой речь. Повторите её, пожалуйста.".into());
        }
        let f = self.about.lock().unwrap().clone();
        t.model = f();
        self.misses.add(t)?;
        *self.fix.lock().unwrap() = Some(Instant::now());
        Ok("Записал эту ошибку на вашем компьютере. Что нужно было сделать?".into())
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
    fn asking(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }
    pub(crate) fn guard_now(&self) -> Option<Arc<dyn Guard>> {
        self.st.lock().unwrap().guard.clone()
    }
    fn is_command(&self, said: &str) -> bool {
        is_command(said) || self.extras.is_own(said)
    }
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    pub fn answered(&self) -> bool {
        !self.st.lock().unwrap().last_answer.is_empty()
    }

    // -- вход ----------------------------------------------------------------------

    /// Распознанная с микрофона фраза; ago — сколько секунд назад её начали. Не к нам — забываем.
    pub fn hear(self: &Arc<Self>, text: &str, ago: f64) {
        self.spoken.store(true, Ordering::SeqCst);
        let rest = strip_name(text, &self.name());
        // Самих слов в журнале нет: только видно, узнаёт ли помощник своё имя.
        log::info!("обращение: {}", if rest.is_some() { "по имени" } else { "без имени" });
        let named = rest.as_deref().filter(|r| !r.is_empty());
        let said = norm(named.unwrap_or(text));
        let now = Instant::now();
        let back = |s: f64| now.checked_sub(Duration::from_secs_f64(s)).unwrap_or(now);
        let (gap, began, steps, open) = {
            let mut st = self.st.lock().unwrap();
            let gap = back(ago).saturating_duration_since(st.ended).as_secs_f64();
            st.ended = back(ago.min(PAUSE));
            (gap, st.began, st.steps, st.open_until)
        };
        if self.asking() {
            self.answer_to(&said, true);
            return;
        }
        // Под диктовку печатается всё, кроме обращения по имени.
        if self.extras.dictation.on() && !self.busy() {
            let words = named.unwrap_or(text);
            if rest.is_none() || dictate::pieces(words) == [dictate::Piece::End] {
                self.dictated(words);
                return;
            }
        }
        if self.busy() {
            let soon = began.elapsed().as_secs_f64() < self.follow().max(8.0);
            if halts(&said, gap) {
                self.stop();
                // «Нет, открой калькулятор»: вместо прежней просьбы — новая.
                let instead = rx!(r"^(?:(?:нет|не надо|не нужно|не то|стоп|стой|постой|остановись|отмена|отбой|хватит|подожди|погоди|перестань|прекрати|я сказала?|а|лучше) )+").replace(&said, "").into_owned();
                let better = rest.is_some() && instead != said && format!(" {said}").strip_suffix(&instead).is_some_and(|h| h.contains(" лучше "));
                if ((named.is_some() || soon) && self.is_command(&instead)) || better {
                    self.later(&instead);
                }
            } else if rest.is_none() && gap < THINKING && !self.is_command(&said) && self.ex.count() == steps {
                self.go_on(text);
            } else if named.is_some() || (rest.is_none() && self.is_command(&said) && soon) {
                self.later(named.unwrap_or(text));
            }
            return;
        }
        match rest {
            None if open.is_none_or(|o| back(ago) > o) => {}
            Some(r) if r.is_empty() => self.called(),
            Some(r) => self.command(&r),
            None => self.command(text),
        }
    }

    /// Сказано поверх речи помощника. Микрофон слышит и её, поэтому берём только явную просьбу.
    pub fn over(self: &Arc<Self>, text: &str, spoken: &str) {
        self.spoken.store(true, Ordering::SeqCst);
        if self.asking() || self.extras.dictation.on() {
            return; // свой же вопрос с «подтверждаю» не должен себе ответить
        }
        let spoken = norm(spoken);
        let own: Vec<&str> = spoken.split_whitespace().collect();
        let ours = |w: &str| {
            let w = norm(w);
            own.contains(&w.as_str()) || (w.chars().count() >= 5 && own.iter().any(|x| ratio(&w, x) >= 0.8))
        };
        // Просьба без хвоста нашей речи: «открой калькулятор [что сделать]»; пусто, если это всё наше.
        let human = |said: &str| -> String {
            let mut w: Vec<&str> = said.split_whitespace().collect();
            while w.last().is_some_and(|x| ours(x)) {
                w.pop();
            }
            if w.iter().filter(|x| !ours(x)).count() * 2 > w.len() { w.join(" ") } else { String::new() }
        };
        let starts: Vec<usize> = rx!(r"\w+").find_iter(text).flatten().map(|m| m.start()).collect();
        let name = self.name();
        if !own.contains(&norm(&name).as_str()) {
            for &i in starts.iter().rev() {
                match strip_name(&text[i..], &name) {
                    Some(r) if r.is_empty() => {
                        self.voice.hush();
                        self.called();
                        return;
                    }
                    Some(r) => {
                        let said = human(&r);
                        if !said.is_empty() {
                            self.accept(&said);
                            return;
                        }
                    }
                    None => {}
                }
            }
        }
        for i in starts {
            let said = human(&text[i..]);
            if !said.is_empty() && self.is_command(&norm(&said)) {
                self.accept(&said);
                return;
            }
        }
        // «…и ещё погода хорошая, погоди, остановись»: слово остановки среди её собственной речи.
        if norm(text).split_whitespace().any(|w| instant::halt_word(w) && !crate::speech::hers(w, &spoken)) {
            log::info!("остановка посреди своей речи");
            self.stop();
        }
    }

    /// Просьба набрана в окне.
    pub fn typed(self: &Arc<Self>, text: &str) {
        self.spoken.store(false, Ordering::SeqCst);
        self.command(text);
    }

    /// Человек задумался и договаривает: начинаем заново с полной просьбой, пока ничего не сделано.
    fn go_on(self: &Arc<Self>, text: &str) {
        let guard = {
            let mut st = self.st.lock().unwrap();
            let tripped = st.guard.as_ref().is_some_and(|g| g.tripped().is_some());
            if (self.cancelled() || tripped || st.next.is_some()) && !st.more {
                return; // просьбу уже отменили или ждёт другая: чужие слова не добавляем
            }
            if st.joins >= 3 || st.request.chars().count() > 300 {
                return; // похоже, это разговор в комнате, а не просьба
            }
            st.joins += 1;
            log::info!("просьба продолжается");
            let was = st.next.take().unwrap_or_else(|| st.request.clone());
            st.next = Some(format!("{} {text}", was.trim_end_matches([' ', '.', ',', '!', '?', '…'])));
            st.more = true;
            self.cancel.store(true, Ordering::SeqCst);
            st.guard.clone()
        };
        if let Some(g) = guard {
            g.trip("Остановился.");
        }
        self.voice.hush();
        self.view.status("Слушаю дальше", "listen");
        if !self.busy() {
            self.do_next();
        }
    }

    /// Назвали имя и замолчали: даём время подумать.
    pub fn called(self: &Arc<Self>) {
        self.st.lock().unwrap().open_until = Some(Instant::now() + Duration::from_secs_f64(self.follow().max(WAIT_AFTER_NAME)));
        self.view.status("Слушаю", "listen");
        let n = self.chime.fetch_add(1, Ordering::SeqCst) + 1;
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let talking = me.talking.lock().unwrap().clone();
            // поверх начатой просьбы не сигналим
            if me.chime.load(Ordering::SeqCst) == n && !talking() && !me.busy() {
                me.voice.chime();
            }
        });
    }
    fn no_chime(&self) {
        self.chime.fetch_add(1, Ordering::SeqCst);
    }

    fn accept(self: &Arc<Self>, text: &str) {
        log::info!("просьба поверх ответа");
        self.voice.hush();
        if self.busy() { self.later(text) } else { self.command(text) }
    }

    fn later(self: &Arc<Self>, text: &str) {
        log::info!("просьба отложена: ещё выполняется прежняя");
        self.st.lock().unwrap().next = Some(text.into());
        self.view.status("Сделаю следом", "busy");
        if !self.busy() {
            self.do_next(); // прежняя закончилась как раз сейчас
        }
    }

    fn do_next(self: &Arc<Self>) {
        let next = self.st.lock().unwrap().next.take();
        if let Some(t) = next {
            self.command(&t);
        }
    }

    /// Просьба к помощнику: голосом или из строки ввода.
    pub fn command(self: &Arc<Self>, text: &str) {
        let said = norm(text);
        if said.is_empty() {
            return;
        }
        if self.asking() {
            self.answer_to(&said, false);
            return;
        }
        if instant::stop(&said) || instant::shush(&said) {
            self.stop();
            return;
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            self.view.status("Ещё занята. Скажите «отмена», чтобы остановить.", "busy");
            return;
        }
        self.no_chime();
        self.tune(text);
        {
            let mut st = self.st.lock().unwrap();
            if !st.more {
                st.joins = 0;
            }
            (st.request, st.steps, st.more, st.began) = (text.into(), self.ex.count(), false, Instant::now());
        }
        self.cancel.store(false, Ordering::SeqCst);
        self.wiped.store(false, Ordering::SeqCst);
        if !undo::asked(text) {
            self.extras.journal.begin(text);
        }
        self.ex.trace.lock().unwrap().clear();
        // Сразу после «ты сделала не то» человек говорит, что было нужно: запоминаем рядом.
        if self.fix.lock().unwrap().take().is_some_and(|t| t.elapsed() < Duration::from_secs(60)) && ![instant::bye(&said), instant::yes(&said), instant::no(&said), misses::asked(text)].contains(&true) {
            self.misses.meant(text);
        }
        self.voice.hush();
        self.view.heard(text);
        if self.cfg.read().unwrap().log_requests {
            log::info!("просьба: {}", cut(text, 200));
        }
        let (me, text) = (self.clone(), text.to_string());
        std::thread::Builder::new().name("work".into()).spawn(move || me.work(&text)).expect("поток");
    }

    /// Очистить разговор: и на экране, и в памяти модели о последних ответах.
    pub fn wipe(&self) {
        self.agent.forget();
        self.st.lock().unwrap().last_answer.clear();
        self.view.clear();
        self.view.caption("");
    }

    /// Показать ответ текстом, если его не услышат или так просили.
    fn show_text(&self, text: &str) {
        let c = self.cfg.read().unwrap().clone();
        let quiet = window::wanted(if c.caption == "always" { "auto" } else { &c.caption }, c.speak, || self.os.level());
        // Без звука не слышно и сигнала «готово»: тогда пишем и о нём.
        match text.trim() {
            "" if quiet => self.view.caption(&self.local("Готово.")),
            "" => {}
            t if quiet || c.caption == "always" => self.view.caption(t),
            _ => {}
        }
    }

    pub fn stop(&self) {
        self.no_chime();
        self.view.caption("");
        let guard = {
            let mut st = self.st.lock().unwrap();
            st.next = None;
            st.more = false;
            st.open_until = None;
            self.cancel.store(true, Ordering::SeqCst);
            st.guard.clone()
        };
        if let Some(g) = guard {
            g.trip("Остановился."); // прерывает и уже начатую печать или прокрутку
        }
        self.brains.cli.cut();
        self.voice.hush();
        self.reply(false);
        self.end_dictation("Диктовка остановлена.");
        self.view.status("Остановлено", "idle");
    }

    // -- подтверждение ---------------------------------------------------------------

    /// Спросить человека. Нет ответа — значит нет. Ответить может только голос или кнопка.
    pub fn confirm(&self, what: &str) -> bool {
        let guard = self.st.lock().unwrap().guard.clone();
        *self.answer.lock().unwrap() = None;
        self.asked.store(true, Ordering::SeqCst);
        if let Some(g) = &guard {
            g.pause(); // мышь к кнопке «Да» — не перехват управления
        }
        self.view.ask(Some(what));
        let asked = if self.english() {
            let q = crate::lang::en(what);
            let mut c = q.chars();
            format!("{}{}? Say: confirm.", c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default(), c.as_str())
        } else {
            question(what)
        };
        self.voice.say(&asked);
        // Время на ответ идёт с момента, когда вопрос договорён: до этого микрофон слышит самого помощника.
        let wait = Duration::from_secs_f64(self.cfg.read().unwrap().confirm_seconds);
        let (mut end, limit) = (Instant::now() + wait, Instant::now() + wait + Duration::from_secs(30));
        let mut a = self.answer.lock().unwrap();
        while a.is_none() && Instant::now() < end.min(limit) {
            a = self.replied.wait_timeout(a, Duration::from_millis(100)).unwrap().0;
            if self.voice.busy() {
                end = Instant::now() + wait;
            }
        }
        let ok = *a == Some(true) && !self.cancelled();
        drop(a);
        log::info!("подтверждение: {} -> {}", cut(what, 80), if ok { "да" } else { "нет" });
        self.asked.store(false, Ordering::SeqCst);
        self.view.ask(None);
        if let Some(g) = &guard {
            g.resume();
        }
        ok
    }

    /// На последний вопрос ответили именно «нет», а не промолчали.
    pub(crate) fn said_no(&self) -> bool {
        *self.answer.lock().unwrap() == Some(false) && !self.cancelled()
    }

    pub fn reply(&self, yes: bool) {
        if self.asking() {
            let mut a = self.answer.lock().unwrap();
            if a.is_none() {
                *a = Some(yes);
                self.replied.notify_all();
            }
        }
    }

    fn answer_to(&self, said: &str, voice: bool) {
        if instant::no(said) {
            self.reply(false); // «нет» важнее: проверяется первым
        } else if instant::yes_voice(said) || (!voice && instant::yes(said)) {
            self.reply(true);
        } else if voice && instant::yes(said) {
            self.view.status("Скажите «подтверждаю»", "ask");
        }
    }

    // -- работа ----------------------------------------------------------------------

    fn work(self: &Arc<Self>, text: &str) {
        let guard = self.os.guard();
        self.st.lock().unwrap().guard = Some(guard.clone());
        if self.cancelled() {
            guard.trip("Остановился."); // «отмена» успела раньше, чем появилась защита
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| if self.cancelled() { Ok(String::new()) } else { self.respond(text) }));
        guard.close();
        self.st.lock().unwrap().guard = None;
        let (mut answer, state) = match r {
            Ok(Ok(a)) => (a, "idle"),
            Ok(Err(e)) => (e.text(), "error"),
            Err(_) => {
                log::error!("сбой при выполнении просьбы");
                ("Что-то сломалось. Подробности в журнале.".to_string(), "error")
            }
        };
        if self.cancelled() {
            if !self.st.lock().unwrap().more {
                self.view.answer(&self.local("Остановлено."));
            }
        } else {
            let c = self.cfg.read().unwrap().clone();
            if self.english() {
                answer = crate::lang::en(&answer);
            } else if c.she() {
                answer = feminine(&answer);
            }
            if !misses::asked(text) {
                *self.turn.lock().unwrap() = Turn { said: text.into(), did: self.ex.trace.lock().unwrap().clone(), answer: answer.clone(), model: String::new() };
            }
            log::info!("ответ: {}", if c.log_requests { cut(&answer, 200) } else { format!("слов {}", answer.split_whitespace().count()) });
            if !self.wiped.swap(false, Ordering::SeqCst) {
                self.view.answer(&if answer.is_empty() { self.local("Готово.") } else { answer.clone() });
            }
            self.show_text(&answer);
            self.view.status(&format!("Скажите «{}»", c.name), state);
            if answer.is_empty() {
                self.voice.chime();
            } else {
                self.st.lock().unwrap().last_answer = answer.clone();
                self.voice.say(&answer);
            }
            if !instant::bye(&norm(text)) {
                self.st.lock().unwrap().open_until = Some(Instant::now() + Duration::from_secs_f64(self.room(&answer)));
            }
        }
        // Отпускается последним: иначе старый ответ прозвучал бы поверх новой просьбы.
        self.busy.store(false, Ordering::SeqCst);
        self.do_next(); // и после прерванной просьбы: её могли договорить
    }

    fn respond(self: &Arc<Self>, said_as: &str) -> Result<String, Trouble> {
        if let Some(e) = crate::lang::asked(said_as) {
            // Русскому собеседнику «говори по-русски» возвращает обычный порядок: отвечать на том языке, на каком обратились.
            let how = if e { "en" } else if crate::lang::has_russian(said_as) { "auto" } else { "ru" };
            let f = self.on_tongue.lock().unwrap().clone();
            f(how);
            self.speak_in(e);
            return Ok(if e { "Хорошо, говорю по-английски." } else { "Хорошо, говорю по-русски." }.into());
        }
        let ru = crate::en::to_ru(said_as);
        let text = ru.as_deref().unwrap_or(said_as);
        let said = norm(text);
        if instant::bye(&said) {
            self.st.lock().unwrap().open_until = None;
            return Ok("Хорошо.".into());
        }
        if misses::asked(text) {
            return self.miss().map_err(Trouble::Off);
        }
        if instant::repeat(&said) {
            let last = self.st.lock().unwrap().last_answer.clone();
            return Ok(if last.is_empty() { "Я ещё ничего не говорил.".into() } else { last });
        }
        let rename = rx!(r"^(?:(?:теперь )?тебя (?:теперь )?(?:зовут|будут звать)|(?:теперь )?твое (?:новое )?имя(?: теперь)?|(?:смени|поменяй|измени) (?:свое )?имя на|называйся|отзывайся на(?: имя)?) ([а-яa-z]{3,20})$");
        if let Some(m) = caps(rename, &said).filter(|m| can_be_name(&m[1])) {
            let q = question(&m[1]);
            let name = q.split('?').next().unwrap_or("").to_string(); // с большой буквы
            let f = self.on_name.lock().unwrap().clone();
            f(&name);
            return Ok(format!("Хорошо, теперь меня зовут {name}."));
        }
        // Перед человеком окно «Киры», и он говорит голосом: «сверни окно» и «что на экране» — о ней. Набранное в её окне — о чужих.
        let front = self.by_voice() && self.in_front();
        if !self.extras.is_own(&said) {
            if let Some(r) = self.about_me(text, front) {
                return r;
            }
        }
        if crate::me::asked(text) {
            let f = self.about.lock().unwrap().clone();
            let said = f();
            if !said.is_empty() {
                return Ok(said);
            }
        }
        let here = front && crate::extras::sight::parse(text) && !crate::extras::sight::names_other(text);
        if here || crate::me::window(text, &self.name()) {
            return self.look_at_me(text);
        }
        self.respond_to(text, true)
    }

    /// Просьбы о самой «Кире»: её окно, разговор с ней, как отвечать и на какой модели работать.
    fn about_me(self: &Arc<Self>, text: &str, front: bool) -> Option<Result<String, Trouble>> {
        if window::clear(text) {
            self.wipe();
            self.wiped.store(true, Ordering::SeqCst);
            return Some(Ok("Разговор очищен.".into()));
        }
        if let Some(h) = window::how(text) {
            let f = self.on_how.lock().unwrap().clone();
            return Some(Ok(f(h)));
        }
        let own = window::asked(text, &self.name(), front).or_else(|| match instant::match_(text).filter(|_| front)?.act {
            Act::Window("close") => Some(Own::Hide),
            Act::Window("minimize") => Some(Own::Minimize),
            Act::Window("maximize") => Some(Own::Maximize),
            _ => None,
        });
        if let Some(o) = own {
            log::info!("своё окно: {o:?}");
            if !self.frame(o) {
                return Some(Err(Trouble::Off("Моё окно сейчас не отвечает. Откройте его двойным щелчком по кружку.".into())));
            }
            return Some(Ok(match o {
                Own::Hide => "Окно закрыто. Я по-прежнему слушаю.".into(),
                Own::Page(p) => format!("Открываю раздел «{}».", window::page_name(p).unwrap_or(p)),
                Own::Show => "Открываю своё окно.".into(),
                _ => String::new(),
            }));
        }
        if let Some(s) = crate::guard::voice::parse(text) {
            let f = self.on_guard.lock().unwrap().clone();
            return Some(f(s).map_err(Trouble::Off));
        }
        let ask = switch::parse(text)?;
        let f = self.on_model.lock().unwrap().clone();
        f(&ask).map(|r| r.map_err(Trouble::Off))
    }

    /// own — можно ли здесь вызвать свою команду человека.
    pub(crate) fn respond_to(self: &Arc<Self>, text: &str, own: bool) -> Result<String, Trouble> {
        if let Some(r) = self.extra(text, own)? {
            return Ok(r);
        }
        let mut tried = vec![];
        if let Some(a) = instant::match_(text) {
            debug_assert_eq!(a.by, Origin::User);
            if matches!(a.act, Act::Type(_)) {
                if let Some(g) = &self.st.lock().unwrap().guard {
                    g.expect(); // печать долгая: движение мыши должно её прервать
                }
            }
            let r = self.ex.run(&a, None);
            // «Включи что-нибудь весёлое» или незнакомое имя кнопки — пусть подумает модель.
            if r.ok || r.stopped || !matches!(a.act, Act::Open { .. } | Act::Click { .. } | Act::Close { .. } | Act::Media { op: "play", .. }) {
                return Ok(r.text);
            }
            if !matches!(a.act, Act::Open { .. } | Act::Click { .. }) {
                tried.push(format!("{} -> {}", a.kind(), r.text));
            }
            log::info!("быстрая команда не подошла, спрашиваю модель");
        }
        self.ask_model(text, tried)
    }

    /// tried — что уже попробовала быстрая команда и что из этого вышло.
    fn ask_model(self: &Arc<Self>, text: &str, tried: Vec<String>) -> Result<String, Trouble> {
        self.brains_ready()?;
        let (hard, text) = wants_hard(&self.as_said(text));
        let b = &self.brains;
        let has = b.has_hard();
        let status = |s: &str| self.view.status(s, "busy");
        let stopped = || self.cancelled();
        let mut out = Reply { text: String::new(), end: End::Hard, done: tried.clone() };
        if !(hard && has) {
            let _t = b.turn(&status, &stopped, true)?;
            status("Думаю");
            out = self.run(&text, &|m| b.easy(m), has, tried, 0)?;
            // Передать некому, а думать дольше эта модель умеет: ещё один заход.
            if out.end == End::Failed && !has && b.deepens(false) {
                out = self.run(&text, &|m| b.easy(m), false, out.done, 2)?;
            }
        }
        if out.end == End::Hard || (out.end == End::Failed && has) {
            log::info!("передаю сложной модели: {}", b.hard_name());
            let _t = b.turn(&status, &stopped, false)?;
            let ask = |w: &str| {
                let ok = self.confirm(w);
                if let Some(g) = &self.st.lock().unwrap().guard {
                    g.forget();
                }
                ok
            };
            return match b.hard(&ask, &status, &stopped) {
                Ok((stream, _back)) => {
                    let mut r = self.run(&text, &*stream, false, out.done, usize::from(out.end == End::Failed))?;
                    if r.end == End::Failed && b.deepens(true) {
                        r = self.run(&text, &*stream, false, r.done, 2)?;
                    }
                    Ok(r.text)
                }
                Err(Trouble::Refused) => Ok(if out.text.is_empty() { "Хорошо, не буду.".into() } else { out.text }),
                Err(e) => Err(e),
            };
        }
        Ok(out.text)
    }

    fn run(&self, text: &str, stream: Stream, may_pass: bool, done: Vec<String>, misses: usize) -> Result<Reply, Trouble> {
        let guard = self.st.lock().unwrap().guard.clone().unwrap_or_else(|| self.os.guard());
        let talk = Talk { say: &|t| { self.show_text(t); self.voice.say(t) }, status: &|s| self.view.status(s, "busy"), guard, cancelled: &|| self.cancelled() };
        self.agent.run(text, &talk, stream, may_pass, done, misses)
    }

    /// Идёт просьба, звучит ответ или можно продолжить без имени.
    pub fn in_talk(&self) -> bool {
        let open = self.st.lock().unwrap().open_until;
        self.busy() || open.is_some_and(|o| self.voice.busy() || Instant::now() < o)
    }

    /// Озвучка закончилась: окно «без имени» отсчитывается от этого момента.
    pub fn spoke(&self) {
        let mut st = self.st.lock().unwrap();
        let until = Instant::now() + Duration::from_secs_f64(self.room(&st.last_answer));
        st.open_until = st.open_until.map(|o| o.max(until));
    }

    pub(crate) fn remind(&self, text: &str) {
        let text = &self.local(text);
        self.view.answer(text);
        if self.extras.has("reminders") {
            // «Отложи на десять минут» — сразу, без имени.
            self.st.lock().unwrap().open_until = Some(Instant::now() + Duration::from_secs_f64(self.follow()));
        }
        self.voice.chime();
        self.voice.say(text);
    }
}

fn is_command(said: &str) -> bool {
    said.split_whitespace().count() > 1 && instant::match_(said).is_some()
}

/// «Отмена», «стоп, я передумал», а сразу после просьбы и «нет, не надо».
fn halts(said: &str, gap: f64) -> bool {
    let first = said.split(' ').next().unwrap_or("");
    instant::stop(said) || instant::stop(first) || instant::shush(said) || (gap < THINKING && instant::no(said))
}
