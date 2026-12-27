//! Модели по подписке. ChatGPT — в chatgpt.rs, здесь — Claude: через официальную программу Anthropic (`claude -p`), без ключа API. Откуда она берётся — helper.rs.
//!
//! Программа только спрашивает и читает ответ: инструменты, настройки, плагины и серверы MCP у неё отключены, поэтому
//! Claude ничего не делает на компьютере сам. Все действия по-прежнему идут через защиту «Киры».

use crate::chatgpt::{self, ChatGpt};
use crate::cloud::Seal;
use crate::helper::Helper;
use crate::llm::{claude_name, off, Msg, Pieces, Speed, Trouble};
use crate::requests;
use crate::ru::cut;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const LOGIN: &str = "Кира не вошла в ваш Claude. Откройте «Настройки», раздел «Модели по подписке», и нажмите «Войти».";

/// Ждущий запуск: программа уже открыта, правила прочитаны, осталось передать просьбу. Экономит секунду-две.
struct Warm {
    key: String,
    child: Child,
    input: ChildStdin,
    /// строки ответа: их читает отдельный поток, поэтому ждать можно с пределом времени
    output: Receiver<String>,
    born: Instant,
}
impl Drop for Warm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Cli {
    /// пустая рабочая папка: чужих файлов и настроек проекта там нет
    dir: PathBuf,
    warm: Arc<Mutex<Option<Warm>>>,
    /// когда лимит подписки снова откроется, секунды Unix
    limit: Arc<Mutex<Option<i64>>>,
    /// сколько раз останавливали: ответ, начатый раньше, обрывается
    cuts: Arc<AtomicU64>,
    /// сменилась модель или программа закрывается: открытое заранее больше не нужно
    age: AtomicU64,
    /// человек остановил просьбу клавишей Esc или мышью
    halted: Mutex<Halted>,
    /// программа Anthropic и вход в неё
    pub helper: Arc<Helper>,
    /// подписка ChatGPT: те же просьбы, другая дорога
    pub chatgpt: Arc<ChatGpt>,
}
pub(crate) type Halted = Arc<dyn Fn() -> bool + Send + Sync>;

/// Сколько модели думать над ответом. fast — быстрее за счёт лимита, умеет только ChatGPT.
#[derive(Clone, Debug, PartialEq)]
pub struct How {
    pub effort: String,
    pub fast: bool,
}
impl From<&str> for How {
    fn from(e: &str) -> Self {
        How { effort: e.into(), fast: false }
    }
}
/// Усилие ChatGPT, пока человек не выбрал своё.
pub const USUAL: &str = "medium";

/// Сколько ждать первого слова и всего ответа.
pub(crate) const FIRST: Duration = Duration::from_secs(90);
pub(crate) const THINK: Duration = Duration::from_secs(300);
pub(crate) const WHOLE: Duration = Duration::from_secs(600);

/// Имя модели подписки; None — такой нет. Модели ChatGPT программа узнаёт от него самого, поэтому списка для них здесь нет.
pub fn name(model: &str) -> Option<String> {
    claude_name(model).map(String::from).or_else(|| chatgpt::mine(model).map(chatgpt::title))
}
/// Кто получает просьбы: под каким именем помнить согласие и как назвать человеку.
pub fn whose(model: &str) -> (&'static str, &'static str) {
    if chatgpt::mine(model).is_some() { ("chatgpt", "ChatGPT") } else { ("claude", "Claude") }
}
/// Чего не хватает, если этой моделью пользоваться пока нельзя.
pub fn missing(model: &str) -> &'static str {
    if chatgpt::mine(model).is_some() { chatgpt::LOGIN } else { LOGIN }
}
/// Когда откроется лимит: «в 21:49», а если не сегодня-завтра — «27 декабря в 00:49».
pub(crate) fn opens(at: i64) -> String {
    use chrono::{Datelike, Timelike};
    let t = crate::extras::remind::local(at);
    let hour = format!("в {}:{:02}", t.hour(), t.minute());
    if at - crate::extras::store::now() < 20 * 3600 { hour } else { format!("{} {} {hour}", t.day(), crate::ru::MONTHS[t.month0() as usize]) }
}

fn text_of(e: &Value) -> Option<&str> {
    (e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta").then(|| e["delta"]["text"].as_str()).flatten()
}

/// Причина словами: что ответила программа, когда ответа Claude нет.
fn why(said: &str) -> Trouble {
    let low = said.to_lowercase();
    if ["/login", "not logged in", "authentication", "oauth", "invalid api key", "401"].iter().any(|w| low.contains(w)) {
        return Trouble::Off(LOGIN.into());
    }
    if ["usage limit", "rate limit", "hit your limit", "limit reached", "429"].iter().any(|w| low.contains(w)) {
        return Trouble::Off("Лимит подписки Claude исчерпан. Подождите или выберите другую модель.".into());
    }
    if ["overloaded", "529", "503"].iter().any(|w| low.contains(w)) {
        return Trouble::Off("Claude перегружен. Повторите через минуту.".into());
    }
    if ["enotfound", "econn", "network", "fetch failed", "timed out", "unable to connect"].iter().any(|w| low.contains(w)) {
        return Trouble::Off("Нет связи с Claude. Проверьте интернет.".into());
    }
    Trouble::Off(if said.trim().is_empty() { "Claude не ответил. Повторите.".into() } else { format!("Claude ответил ошибкой: {}", cut(said.trim(), 160)) })
}

impl Cli {
    pub fn new(home: &Path, seal: Seal, unseal: Seal) -> Self {
        Cli { dir: home.join("claude"), warm: Default::default(), limit: Default::default(), cuts: Default::default(), age: AtomicU64::new(0), halted: Mutex::new(Arc::new(|| false)), helper: Helper::new(home, seal, unseal), chatgpt: ChatGpt::new(home, seal, unseal) }
    }
    /// Как узнать, что человек остановил просьбу.
    pub fn on_halt(&self, f: Halted) {
        *self.chatgpt.halted.lock().unwrap() = f.clone();
        *self.halted.lock().unwrap() = f;
    }
    /// Оборвать ответ, который идёт сейчас.
    pub fn cut(&self) {
        self.cuts.fetch_add(1, Ordering::SeqCst);
        self.chatgpt.cuts.fetch_add(1, Ordering::SeqCst);
    }
    /// Можно ли пользоваться этой моделью: вход выполнен.
    pub fn have(&self, model: &str) -> bool {
        if chatgpt::mine(model).is_some() { self.chatgpt.signed() } else { self.helper.ready() }
    }
    /// Исчерпан ли предел подписки, которой принадлежит модель.
    pub fn spent(&self, model: &str) -> bool {
        if chatgpt::mine(model).is_some() { self.chatgpt.seen().full } else { self.limit().is_some() }
    }
    /// Когда откроется предел Claude, если он исчерпан. ChatGPT этого времени не сообщает.
    pub fn limit(&self) -> Option<i64> {
        self.limit.lock().unwrap().filter(|t| *t > crate::extras::store::now())
    }

    fn open(&self, key: &str, model: &str, effort: &str, system: &str) -> Result<Warm, Trouble> {
        let exe = self.helper.exe().ok_or(Trouble::Off(LOGIN.into()))?;
        let _ = std::fs::create_dir_all(&self.dir);
        // Правила — через файл: длинный текст с переносами строк в аргументах Windows принимает не всегда.
        let rules = self.dir.join("rules.txt");
        if std::fs::read_to_string(&rules).ok().as_deref() != Some(system) {
            std::fs::write(&rules, system).map_err(|e| Trouble::Off(format!("Нет доступа к папке программы: {e}")))?;
        }
        let mut c = Command::new(&exe);
        c.current_dir(&self.dir)
            .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"])
            // Только ответ: ни инструментов, ни чужих настроек, ни записи разговора на диск.
            .args(["--tools", "", "--strict-mcp-config", "--setting-sources", "", "--disable-slash-commands", "--no-session-persistence"])
            .args(["--model", model, "--effort", effort, "--system-prompt-file"])
            .arg(&rules);
        self.helper.dress(&mut c, &exe);
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| Trouble::Off(format!("Программа Claude не запускается: {e}")))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (Some(input), Some(output)) = (input, output) else { return off("Программа Claude не запускается.") };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Warm { key: key.into(), child, input, output: rx, born: Instant::now() })
    }

    /// Открыть заранее: первая просьба ответит быстрее.
    pub fn warm(self: &Arc<Self>, model: &str, how: impl Into<How>, system: &str) {
        let effort = &how.into().effort;
        if chatgpt::mine(model).is_some() {
            return self.chatgpt.warm();
        }
        let key = format!("{model}\n{effort}\n{}\n{system}", self.helper.age());
        if self.warm.lock().unwrap().as_ref().is_some_and(|w| w.key == key) || !self.helper.ready() {
            return;
        }
        let (me, model, effort, system) = (self.clone(), model.to_string(), effort.to_string(), system.to_string());
        let age = self.age.load(Ordering::SeqCst);
        std::thread::spawn(move || match me.open(&key, &model, &effort, &system) {
            Ok(w) => {
                let mut place = me.warm.lock().unwrap();
                if me.age.load(Ordering::SeqCst) == age {
                    *place = Some(w);
                }
            }
            Err(e) => log::warn!("Claude заранее не открылся: {}", e.text()),
        });
    }
    pub fn close(&self) {
        let mut place = self.warm.lock().unwrap();
        self.age.fetch_add(1, Ordering::SeqCst);
        *place = None;
    }

    /// Ответ по кусочкам. У Claude каждая просьба — новый разговор: всё нужное в ней уже есть.
    pub fn stream(self: &Arc<Self>, messages: &[Msg], model: &str, how: impl Into<How>) -> Result<Pieces<'static>, Trouble> {
        let how = how.into();
        if let Some(m) = chatgpt::mine(model) {
            return self.chatgpt.stream(messages, m, &how);
        }
        crate::guard::permit("claude-plan")?;
        let effort = &how.effort;
        if let Some(t) = self.limit() {
            return off(format!("Лимит подписки Claude исчерпан. Он откроется {}.", opens(t)));
        }
        let system = messages.iter().filter(|m| m.role == "system").map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n");
        let key = format!("{model}\n{effort}\n{}\n{system}", self.helper.age());
        let ready = self.warm.lock().unwrap().take().filter(|w| w.key == key && w.born.elapsed() < Duration::from_secs(1800));
        let hot = ready.is_some();
        let mut w = match ready {
            Some(w) => w,
            None => self.open(&key, model, effort, &system)?,
        };
        let line = json!({"type": "user", "message": {"role": "user", "content": content(messages)}}).to_string() + "\n";
        let sent = |w: &mut Warm| w.input.write_all(line.as_bytes()).and_then(|_| w.input.flush());
        if sent(&mut w).is_err() {
            // Ждавший запуск успел закрыться: открываем новый.
            w = self.open(&key, model, effort, &system)?;
            if sent(&mut w).is_err() {
                let said: Vec<String> = w.output.try_iter().take(20).collect();
                return Err(why(&said.join(" ")));
            }
        }
        // Следующая просьба почти всегда с теми же правилами.
        self.warm(model, effort.as_str(), &system);
        let size = messages.iter().map(|m| m.content.chars().count()).sum();
        let ticket = requests::begin_to("claude-plan", claude_name(model).unwrap_or(model), 0, messages);
        Ok(Box::new(Answer { w, began: Instant::now(), first: 0.0, size, hot, ticket, done: false, limit: self.limit.clone(), some: false, patience: if effort == "low" { FIRST } else { THINK }, cuts: (self.cuts.clone(), self.cuts.load(Ordering::SeqCst)), halted: self.halted.lock().unwrap().clone(), helper: self.helper.clone() }))
    }
}

/// Разговор одним сообщением: программы подписок принимают только слова пользователя.
pub(crate) fn talk(messages: &[Msg]) -> String {
    let talk: Vec<&Msg> = messages.iter().filter(|m| m.role != "system").collect();
    match talk[..] {
        [one] => one.content.clone(),
        _ => {
            let (last, past) = talk.split_last().expect("пустая просьба");
            let past: String = past.iter().map(|m| format!("{}: {}\n\n", if m.role == "user" { "Собеседник" } else { "Ты" }, m.content)).collect();
            format!("Разговор до этого:\n{past}Новое сообщение собеседника:\n{}", last.content)
        }
    }
}
fn content(messages: &[Msg]) -> Value {
    let (talk, text) = (messages.iter().filter(|m| m.role != "system"), talk(messages));
    let mut out: Vec<Value> = talk.filter_map(|m| m.image.as_deref()).filter_map(|i| i.split_once("base64,")).map(|(_, b)| json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b}})).collect();
    out.push(json!({"type": "text", "text": text}));
    json!(out)
}

struct Answer {
    w: Warm,
    began: Instant,
    first: f64,
    size: usize,
    hot: bool,
    ticket: requests::Ticket,
    done: bool,
    some: bool,
    limit: Arc<Mutex<Option<i64>>>,
    patience: Duration,
    cuts: (Arc<AtomicU64>, u64),
    halted: Halted,
    helper: Arc<Helper>,
}

impl Answer {
    fn note(&mut self, u: &Value) {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let (reused, prompt) = (n("cache_read_input_tokens"), n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens"));
        let (wrote, gap) = (n("output_tokens"), self.began.elapsed().as_secs_f64() - self.first);
        let s = Speed { write_tps: if wrote > 8 && gap > 0.05 { (wrote - 1) as f64 / gap } else { 0.0 }, prompt, written: wrote, first_s: self.first, ..Default::default() };
        self.ticket.edit(|r| {
            (r.prompt, r.reused, r.written) = (Some(prompt), Some(reused), Some(wrote));
            r.write_tps = Some(s.write_tps).filter(|x| *x > 0.0);
        });
    }
}

impl Iterator for Answer {
    type Item = Result<String, Trouble>;
    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            if self.cuts.0.load(Ordering::SeqCst) != self.cuts.1 || (self.halted)() {
                self.done = true; // программу закроет Drop, остаток ответа не нужен
                self.ticket.ends("stopped");
                return None;
            }
            // Сама программа повторяла бы оборванный запрос долго и молча: закрываем её.
            if let Some(e) = self.ticket.cut() {
                self.done = true;
                return Some(Err(e));
            }
            let line = match self.w.output.recv_timeout(Duration::from_millis(200)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    let spent = self.began.elapsed();
                    if spent < WHOLE && (self.some || spent < self.patience) {
                        continue;
                    }
                    self.done = true;
                    self.ticket.ends("error");
                    return Some(off("Claude не ответил вовремя. Повторите или проверьте интернет."));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.done = true;
                    self.ticket.ends(if self.some { "done" } else { "error" });
                    return (!self.some).then(|| Err(why("")));
                }
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            match v["type"].as_str().unwrap_or("") {
                "stream_event" => {
                    let e = &v["event"];
                    if let Some(t) = text_of(e).filter(|t| !t.is_empty()) {
                        if !self.some {
                            (self.some, self.first) = (true, self.began.elapsed().as_secs_f64());
                            let first = self.first;
                            self.ticket.edit(|r| (r.state, r.first_s) = ("writing", Some(first)));
                        }
                        return Some(Ok(t.into()));
                    }
                    if e["delta"]["type"] == "thinking_delta" {
                        self.ticket.edit(|r| r.state = "thinking");
                    }
                }
                "rate_limit_event" => {
                    let i = &v["rate_limit_info"];
                    // Сверх подписки Claude берёт доплату: на это человек не соглашался, следующих просьб не будет.
                    let over = i["status"] == "rejected" || i["isUsingOverage"] == true;
                    *self.limit.lock().unwrap() = over.then(|| i["resetsAt"].as_i64()).flatten();
                }
                "result" => {
                    self.done = true;
                    self.note(&v["usage"]);
                    let bad = v["is_error"].as_bool().unwrap_or(false);
                    self.ticket.ends(if bad { "error" } else { "done" });
                    log::info!("Claude по подписке: запрос {} знаков, первое слово через {:.1} с, всего {:.1} с{}", self.size, self.first, self.began.elapsed().as_secs_f64(), if self.hot { "" } else { ", с запуском" });
                    if bad {
                        let e = why(v["result"].as_str().unwrap_or(""));
                        if e.text() == LOGIN {
                            self.helper.lost();
                        }
                        return Some(Err(e));
                    }
                    self.helper.works();
                    // Ответ без кусочков: старая версия программы их не присылает.
                    return v["result"].as_str().filter(|t| !self.some && !t.is_empty()).map(|t| Ok(t.to_string()));
                }
                _ => {}
            }
        }
        None
    }
}
