//! Две модели, как в OpenClaw: быстрая для обычных просьб и умная для трудных.

use crate::cli::{Cli, How, USUAL};
use crate::config::Config;
use crate::engine::Want;
use crate::light::{Is, Light};
use crate::llm::{claude, claude_name, off, Llm, Msg, Pace, Pieces, Trouble};
use crate::ru::cut;
use crate::rx;
use crate::strata::{Strata, StrataError};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

/// «Подумай как следует, почему…» -> (true, «почему…»).
pub fn wants_hard(text: &str) -> (bool, String) {
    let trim = |s: &str| s.trim_matches([' ', ',', '.', ';', ':', '-']).to_string();
    let r = rx!(r"(?i)(?:^|[\s,.;:-]+)(?:хорошенько |как следует |получше |внимательно )?(?:по)?думай (?:как следует|хорошенько|хорошо|получше|внимательно|глубже|над этим)(?=[\s,.!?;:-]|$)[\s,.;:-]*|(?:^|[\s,.;:-]+)(?:используй|возьми|подключи|включи|спроси) (?:сложную|умную|большую) модель(?=[\s,.!?;:-]|$)[\s,.;:-]*");
    let rest = trim(&r.replacen(text, 1, " "));
    if rest == trim(text) {
        return crate::en::hard(text);
    }
    (true, if rest.is_empty() { text.to_string() } else { rest })
}

pub type Stream = Box<dyn Fn(&[Msg]) -> Result<Pieces<'static>, Trouble> + Send + Sync>;
type Hook<T> = Mutex<Arc<T>>;
type Links = dyn Fn(&str) -> Result<(Arc<Llm>, String), String> + Send + Sync;

pub struct Brains {
    cfg: Arc<RwLock<Config>>,
    pub llm: Arc<Llm>,
    pub strata: Arc<Strata>,
    pub light: Arc<Light>,
    /// Claude по подписке
    pub cli: Arc<Cli>,
    /// модель поставщика по его имени: «openai»
    pub links: Hook<Links>,
    pub key: Mutex<String>,
    pub claude_url: String,
    /// в Strata загружена модель
    pub big: AtomicBool,
    /// Strata открыта
    pub open: AtomicBool,
    /// модель меняется: «пропала» не значит «сломалась»
    pub swapping: AtomicBool,
    /// разговор продолжается: прежнюю модель пока не возвращаем
    pub hold: Hook<dyn Fn() -> bool + Send + Sync>,
    /// нужен новый ключ Claude
    pub on_key: Hook<dyn Fn() + Send + Sync>,
    pub retry: Duration,
    /// одновременно идёт либо просьба, либо одна смена модели
    turn: Mutex<()>,
    /// сейчас вместо облачной отвечает эта модель на компьютере
    pub instead: Mutex<Option<String>>,
    /// вместо облачной стала отвечать модель на компьютере (имя) или облачная вернулась (None)
    pub on_local: Hook<dyn Fn(Option<&str>) + Send + Sync>,
    /// какую модель вернуть после сложной; ждёт ли её кто-то
    back: Mutex<(Option<String>, bool)>,
}

pub type Status<'a> = &'a dyn Fn(&str);
type Tell<'a> = &'a dyn Fn(&str, Option<u32>);

fn sad(e: StrataError) -> Trouble {
    Trouble::Off(e.text)
}

impl Brains {
    pub fn new(cfg: Arc<RwLock<Config>>, llm: Arc<Llm>, strata: Arc<Strata>, light: Arc<Light>, keys: (crate::cloud::Seal, crate::cloud::Seal)) -> Arc<Self> {
        let cli = Arc::new(Cli::new(&cfg.read().unwrap().home, keys.0, keys.1));
        Arc::new(Brains {
            links: Mutex::new(Arc::new(|_| Err("Поставщик не подключён.".into()))), cli, cfg, llm, strata, light, key: Default::default(), claude_url: "https://api.anthropic.com/v1/messages".into(), big: AtomicBool::new(true), open: AtomicBool::new(true), swapping: AtomicBool::new(false),
            hold: Mutex::new(Arc::new(|| false)), on_key: Mutex::new(Arc::new(|| {})), retry: Duration::from_secs(2), turn: Mutex::new(()), instead: Mutex::new(None), on_local: Mutex::new(Arc::new(|_| {})), back: Mutex::new((None, false)),
        })
    }
    fn is(&self, f: &AtomicBool) -> bool {
        f.load(Ordering::SeqCst)
    }
    fn hard_cfg(&self) -> String {
        self.cfg.read().unwrap().hard.clone()
    }

    /// Дождаться своей очереди к модели Strata; своей модели её смена не мешает.
    pub fn turn(&self, status: Status, stopped: &dyn Fn() -> bool, easy: bool) -> Result<Option<MutexGuard<'_, ()>>, Trouble> {
        if easy && self.own() {
            return Ok(None);
        }
        let mut told = false;
        loop {
            if let Ok(g) = self.turn.try_lock() {
                return Ok(Some(g));
            }
            if stopped() {
                return off("Остановлено.");
            }
            if !told {
                status("Жду, пока загрузится модель");
                told = true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Обычные просьбы выполняет Claude по подписке: какая модель.
    pub fn by_cli(&self) -> Option<String> {
        Some(self.cfg.read().unwrap().cli.clone()).filter(|m| !m.is_empty())
    }

    /// Какая модель подписки решает трудное; None — не подписка.
    pub fn hard_cli(&self) -> Option<String> {
        let h = self.hard_cfg();
        h.strip_prefix("cli:").map(String::from).or_else(|| self.by_cli().filter(|_| h == "think"))
    }
    /// С каким усилием спрашивать модель подписки. hard — для трудной задачи.
    ///
    /// ChatGPT: обычная просьба — среднее усилие; поиск и долгое дело — как у трудных задач, по умолчанию быстрее (Fast);
    /// не получилось два раза — высокое и без Fast: вместе они расходуют лимит слишком быстро. Свой выбор человека важнее,
    /// кроме последнего случая: меньше высокого усилие тогда не бывает.
    pub fn how(&self, model: &str, hard: bool, messages: &[Msg]) -> How {
        let mine = self.by_cli();
        if crate::chatgpt::mine(model).is_none() {
            return if !hard { "low" } else if mine.as_deref() == Some(model) { "high" } else { "medium" }.into();
        }
        let pace = messages.last().map_or(Pace::Usual, |m| m.pace);
        let long = hard || (pace > Pace::Usual && self.hard_cli().as_deref() == Some(model));
        let c = self.cfg.read().unwrap();
        let (effort, fast) = if long { (&c.hard_effort, c.hard_fast) } else { (&c.cli_effort, c.cli_fast) };
        let effort = if effort.is_empty() { USUAL } else { effort };
        How { effort: if pace == Pace::Stuck { self.cli.chatgpt.at_least(model, effort, "high") } else { effort.into() }, fast: fast.unwrap_or(long && pace != Pace::Stuck) }
    }
    /// Может ли эта модель, если не вышло, подумать дольше.
    pub fn deepens(&self, hard: bool) -> bool {
        let m = if hard { self.hard_cli() } else { self.by_cli() };
        m.is_some_and(|m| crate::chatgpt::mine(&m).is_some())
    }

    /// Обычные просьбы выполняет поставщик в интернете: какой.
    pub fn by_api(&self) -> Option<String> {
        Some(self.cfg.read().unwrap().api.clone()).filter(|m| !m.is_empty())
    }
    fn api(&self, id: &str) -> Result<(Arc<Llm>, String), Trouble> {
        let f = self.links.lock().unwrap().clone();
        f(id).map_err(Trouble::Off)
    }
    /// Кто в интернете выполняет обычные просьбы, словами. None — модель на этом компьютере.
    pub fn away(&self) -> Option<String> {
        if let Some(m) = self.by_cli() {
            return Some(crate::cli::name(&m).unwrap_or_else(|| "Claude".into()));
        }
        self.by_api().map(|id| self.api(&id).map_or_else(|_| "Модель в интернете".into(), |x| x.1))
    }

    /// Модель для команд отвечает на обычные просьбы. На процессоре она медленнее Strata: тогда она запасная.
    pub fn light_on(&self) -> bool {
        self.light.on() && (self.light.is() == Is::Gpu || !self.is(&self.big))
    }

    /// Запущенная здесь же другая модель: годится, если отвечать больше некому.
    fn spare(&self) -> Option<Arc<Llm>> {
        if self.is(&self.big) {
            return None;
        }
        let slots = self.light.engine.slots();
        slots.into_iter().find_map(|s| s.run.map(|r| r.llm.clone()))
    }

    /// Отвечает модель самой «Киры», а не Strata.
    pub fn own(&self) -> bool {
        self.away().is_some() || self.light_on() || self.spare().is_some()
    }

    pub fn easy(self: &Arc<Self>, messages: &[Msg]) -> Result<Pieces<'static>, Trouble> {
        self.write(messages, 0)
    }

    // -- вместо облачной ----------------------------------------------------------------------

    /// Через какое облачное подключение отвечает эта модель.
    pub fn conn_of(model: &str) -> &'static str {
        if crate::chatgpt::mine(model).is_some() { "chatgpt" } else { "claude-plan" }
    }
    /// Какие облачные подключения заняты обычными и трудными просьбами.
    pub fn uses(&self) -> Vec<&'static str> {
        let of_api = |id: &str| Some(crate::guard::registry::id(id));
        let h = self.hard_cfg();
        let easy = self.by_cli().map(|m| Self::conn_of(&m)).or_else(|| of_api(&self.by_api()?));
        let hard = if claude_name(&h).is_some() { Some("claude") } else { h.strip_prefix("cli:").map(Self::conn_of).or_else(|| of_api(h.strip_prefix("api:")?)) };
        easy.into_iter().chain(hard).collect()
    }
    /// Есть ли на компьютере кому ответить вместо облачной. Быстро: ничего не запускает.
    pub fn has_local(&self) -> bool {
        self.light.have() || self.light.engine.slots().iter().any(|s| s.run.is_some()) || (self.is(&self.big) && crate::guard::links::server().is_some_and(|l| l.place == crate::guard::registry::Place::Device)) || crate::guard::center::here().is_some_and(|g| g.settings().locals.iter().any(|l| l.strip_prefix("local:").is_some_and(|p| PathBuf::from(p).is_file())))
    }
    /// Запасная модель на этом компьютере: выбранная человеком, а если не выбрана — какая есть. Не запущена — запускаем.
    fn near(&self, id: &str, see: bool) -> Result<(Arc<Llm>, String), String> {
        let g = crate::guard::center::here();
        let s = g.as_ref().map(|g| g.settings()).unwrap_or_default();
        let mut want: Vec<String> = s.rules.each.get(id).filter(|r| r.by == crate::guard::policy::Use::Own).and_then(|r| r.local.clone()).into_iter().chain(s.locals).collect();
        want.extend(["running", "light", "server"].map(String::from));
        let mut why = String::new();
        for w in want {
            let got: Result<(Arc<Llm>, String, bool), String> = match w.as_str() {
                "running" => self.light.engine.slots().into_iter().find_map(|s| s.run.map(|r| (r.llm.clone(), s.name.clone(), r.sees))).ok_or_else(String::new),
                "light" if self.light.have() => self.light.file().and_then(|p| self.lift(&p)),
                "server" => match self.llm.name() {
                    Ok(n) if self.llm.near(&n) => Ok((self.llm.clone(), n, false)),
                    Ok(n) => Err(format!("Модель {n} работает не на этом компьютере.")),
                    Err(e) => Err(e.text()),
                },
                p => p.strip_prefix("local:").map_or_else(|| Err(String::new()), |p| self.lift(&PathBuf::from(p))),
            };
            match got {
                Ok((l, n, sees)) if sees || !see => return Ok((l, n)),
                Ok((_, n, _)) => why = format!("Модель {n} на этом компьютере не понимает картинки."),
                Err(e) if !e.is_empty() => {
                    log::warn!("запасная модель {w}: {e}");
                    why = e;
                }
                Err(_) => {}
            }
        }
        Err(if why.is_empty() { "На компьютере нет модели, которая могла бы ответить вместо неё.".into() } else { why })
    }
    /// Спросить запасную модель по-настоящему, одним словом. Имя и ответ.
    pub fn try_local(&self, id: &str) -> Result<(String, String), String> {
        let (llm, name) = self.near(id, false)?;
        let mut said = String::new();
        for p in llm.stream(&[crate::llm::msg("user", "Ответь одним словом: да")], false, 16).map_err(|e| e.text())? {
            said.push_str(&p.map_err(|e| e.text())?);
        }
        Ok((name, said))
    }
    /// Запустить модель из файла, если ещё не запущена.
    fn lift(&self, path: &std::path::Path) -> Result<(Arc<Llm>, String, bool), String> {
        let e = &self.light.engine;
        let run = match e.ready(path) {
            Some(r) => r,
            None => {
                let p = (self.light.look)(path).ok_or("Файл модели не читается.")?;
                let ctx = if self.light.file().is_ok_and(|f| f == path) { crate::light::CTX } else { self.cfg.read().unwrap().context };
                e.start(path, &p, &(self.light.hardware)(), ctx, Want::Any, &[])?.0
            }
        };
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok((run.llm.clone(), name, run.sees))
    }
    /// Приготовить запасную модель заранее: запуск занимает до минуты, а просьба может прийти сразу.
    pub fn prepare(&self, id: &str) {
        if let Err(e) = self.near(id, false) {
            log::info!("запасной модели нет: {e}");
        }
    }
    /// Ответить здесь вместо закрытого подключения. why — почему оно закрыто.
    fn here(&self, id: &str, messages: &[Msg], think: bool, max: u32, why: String) -> Result<Pieces<'static>, Trouble> {
        let local = crate::guard::door().is_some_and(|d| d.state().ask(id).0.local);
        if !local {
            return Err(Trouble::Guard(why));
        }
        let see = messages.iter().any(|m| m.image.is_some());
        let (llm, name) = self.near(id, see).map_err(|e| Trouble::Guard(format!("{why} {e}")))?;
        if self.instead.lock().unwrap().replace(name.clone()).is_none() {
            log::info!("вместо облачной отвечает {name}");
            if let Some(g) = crate::guard::center::here() {
                g.journal.add(crate::guard::journal::Kind::ToLocal, &[id], &name);
            }
            let f = self.on_local.lock().unwrap().clone();
            f(Some(&name));
        }
        // Правила для облачной говорят «через интернет»: для этой просьбы это уже не так, но на ответ не влияет.
        llm.stream(messages, think, max)
    }
    /// Ответ облачной — с подстраховкой: закрыли до первого слова — ту же просьбу выполнит модель на компьютере.
    pub fn safe(self: &Arc<Self>, id: &'static str, messages: &[Msg], think: bool, max: u32, ask: impl FnOnce() -> Result<Pieces<'static>, Trouble>) -> Result<Pieces<'static>, Trouble> {
        let mut now = match ask() {
            Ok(p) => p,
            Err(Trouble::Guard(why)) => return self.here(id, messages, think, max, why),
            Err(e) => return Err(e),
        };
        let (me, messages) = (self.clone(), messages.to_vec());
        let (mut spoke, mut moved) = (false, false);
        Ok(Box::new(std::iter::from_fn(move || {
            let p = now.next();
            match p {
                Some(Err(Trouble::Guard(why))) if !spoke && !moved => {
                    moved = true;
                    match me.here(id, &messages, think, max, why) {
                        Ok(p) => {
                            now = p;
                            now.next()
                        }
                        Err(e) => Some(Err(e)),
                    }
                }
                Some(Ok(t)) => {
                    if !t.is_empty() && !spoke {
                        spoke = true;
                        if !moved && me.instead.lock().unwrap().take().is_some() {
                            if let Some(g) = crate::guard::center::here() {
                                g.journal.add(crate::guard::journal::Kind::ToCloud, &[id], "");
                            }
                            let f = me.on_local.lock().unwrap().clone();
                            f(None);
                        }
                    }
                    Some(Ok(t))
                }
                p => p,
            }
        })))
    }
    /// Куда в интернете уходит текст просьбы. None — остаётся на этом компьютере.
    /// Первое — под каким именем помнить согласие, второе — как назвать человеку.
    pub fn cloud(&self) -> Option<(String, String)> {
        if let Some(m) = self.by_cli() {
            let (id, name) = crate::cli::whose(&m);
            return Some((id.into(), name.into()));
        }
        if let Some(id) = self.by_api() {
            let name = crate::cloud::provider(&id).map_or("модель в интернете", |p| p.name).to_string();
            return Some((id, name));
        }
        // Своя модель может не ответить, и тогда просьбу получит этот адрес.
        (!self.cfg.read().unwrap().is_local()).then(|| ("server".into(), "модель в интернете".into()))
    }

    /// Есть ли сейчас кому посмотреть на снимок.
    pub fn sees(&self) -> bool {
        self.away().is_some() || self.light.run().is_some_and(|r| r.sees)
    }

    /// Вопрос со снимком: отвечает только модель для команд, если у неё есть зрение.
    pub fn see(self: &Arc<Self>, messages: &[Msg]) -> Result<Pieces<'static>, Trouble> {
        if let Some(m) = self.by_cli() {
            return self.safe(Self::conn_of(&m), messages, false, 600, || self.cli.stream(messages, &m, self.how(&m, false, messages)));
        }
        if let Some(id) = self.by_api() {
            let llm = self.api(&id)?.0;
            return self.safe(crate::guard::registry::id(&id), messages, false, 600, || llm.stream(messages, false, 600));
        }
        match self.light.run() {
            Some(run) if run.sees => run.llm.stream(messages, false, 600),
            Some(_) => off("У модели для команд нет файла зрения. Скачайте его в разделе «Возможности»."),
            None => off("Зрению нужна модель для голосовых команд, а она не запущена. Включите её в разделе «Модели»."),
        }
    }

    /// max — предел ответа в токенах, 0 — обычный.
    pub fn write(self: &Arc<Self>, messages: &[Msg], max: u32) -> Result<Pieces<'static>, Trouble> {
        if let Some(m) = self.by_cli() {
            return self.safe(Self::conn_of(&m), messages, false, max, || self.cli.stream(messages, &m, self.how(&m, false, messages)));
        }
        if let Some(id) = self.by_api() {
            let llm = self.api(&id)?.0;
            return self.safe(crate::guard::registry::id(&id), messages, false, max, || llm.stream(messages, false, max));
        }
        if let Some(run) = self.light.run().filter(|_| self.light_on()) {
            match run.llm.stream(messages, false, max) {
                Ok(p) => return Ok(p),
                Err(e) => {
                    log::warn!("модель для команд не ответила: {}", e.text());
                    self.light.check();
                }
            }
            // Причину запрета не подменяем: «повторите через минуту» тут неправда.
            return self.safe("server", messages, false, max, || self.llm.stream(messages, false, max)).or_else(|e| if matches!(e, Trouble::Guard(_)) { Err(e) } else { off("Модель для команд не ответила. Повторите через минуту.") });
        }
        match self.spare() {
            Some(llm) => llm.stream(messages, false, max),
            None => self.safe("server", messages, false, max, || self.llm.stream(messages, false, max)),
        }
    }

    /// Есть ли кому передать трудное; без помощи модель справляется сама.
    pub fn has_hard(&self) -> bool {
        let h = self.hard_cfg();
        if h.starts_with("cli:") || h.starts_with("api:") || (h == "think" && self.away().is_some()) {
            return true;
        }
        if !self.own() {
            return h != "off";
        }
        claude_name(&h).is_some() || (h == "think" && self.is(&self.big)) || (h.starts_with("strata:") && self.is(&self.open)) || h.strip_prefix("local:").is_some_and(|p| PathBuf::from(p).is_file())
    }

    pub fn hard_name(&self) -> String {
        let h = self.hard_cfg();
        if let Some(n) = crate::cli::name(h.trim_start_matches("cli:")) {
            return n;
        }
        if let Some(id) = h.strip_prefix("api:") {
            return self.api(id).map_or_else(|_| "модель в интернете".into(), |x| x.1);
        }
        if h == "think" {
            return "размышление".into();
        }
        let s = h.trim_start_matches("strata:").trim_start_matches("local:");
        cut(s.rsplit(['/', '\\']).next().unwrap_or(s).trim_end_matches(".gguf"), 60)
    }

    /// Сложная модель на время одной просьбы. Второе значение возвращает прежнюю модель, когда его отпустят.
    pub fn hard(self: &Arc<Self>, confirm: &dyn Fn(&str) -> bool, status: Status, stopped: &dyn Fn() -> bool) -> Result<(Stream, Option<Back>), Trouble> {
        let h = self.hard_cfg();
        let near = self.by_api();
        let id = if claude_name(&h).is_some() { Some("claude") } else if let Some(m) = h.strip_prefix("cli:").map(String::from).or(self.by_cli().filter(|_| h == "think")) { Some(Self::conn_of(&m)) } else { h.strip_prefix("api:").map(String::from).or(near.clone().filter(|_| h == "think")).map(|a| crate::guard::registry::id(&a)) };
        let to = id.unwrap_or("");
        // Закрыто заранее — не спрашиваем разрешения отправить в интернет: отвечать будет модель здесь.
        if let Some(d) = crate::guard::door().filter(|_| id.is_some()) {
            let v = d.state().ask(to).0;
            if !v.allow && v.local && !v.status.busy() {
                status("Обдумываю");
                let me = self.clone();
                return Ok((Box::new(move |m| me.here(to, m, true, 0, crate::guard::reason(to).unwrap_or_default())), None));
            }
        }
        if let Some(name) = claude_name(&h) {
            let key = self.key.lock().unwrap().clone();
            if key.is_empty() {
                self.ask_key();
                return Err(Trouble::Key("Для Claude нужен ключ. Добавьте его в настройках.".into()));
            }
            if !confirm(&format!("отправить просьбу, последние ответы{} и текст окон в {name} через интернет", if self.cfg.read().unwrap().has("memory") { ", память о вас" } else { "" })) {
                return Err(Trouble::Refused);
            }
            status(&format!("Спрашиваю {name}"));
            let me = self.clone();
            return Ok((Box::new(move |m| me.safe(to, m, true, 0, || claude(&me.claude_url, &key, &h, m).inspect_err(|e| if matches!(e, Trouble::Key(_)) { me.ask_key() }))), None));
        }
        let mine = self.by_cli();
        if let Some(model) = h.strip_prefix("cli:").map(String::from).or(mine.clone().filter(|_| h == "think")) {
            let name = crate::cli::name(&model).unwrap_or_else(|| "Claude".into());
            // Обычные просьбы и так уходят туда же: спрашивать отдельно не о чем.
            if mine.as_deref().is_none_or(|m| crate::cli::whose(m) != crate::cli::whose(&model)) && !confirm(&format!("отправить просьбу, последние ответы{} и текст окон в {name} через интернет", if self.cfg.read().unwrap().has("memory") { ", память о вас" } else { "" })) {
                return Err(Trouble::Refused);
            }
            status(&format!("Спрашиваю {name}"));
            let (cli, me) = (self.cli.clone(), self.clone());
            return Ok((Box::new(move |m| me.safe(to, m, true, 0, || cli.stream(m, &model, me.how(&model, true, m)))), None));
        }
        if let Some(id) = h.strip_prefix("api:").map(String::from).or(near.clone().filter(|_| h == "think")) {
            let (llm, name) = self.api(&id)?;
            if near.as_deref() != Some(&id) && !confirm(&format!("отправить просьбу, последние ответы{} и текст окон в {name} через интернет", if self.cfg.read().unwrap().has("memory") { ", память о вас" } else { "" })) {
                return Err(Trouble::Refused);
            }
            status(&format!("Спрашиваю {name}"));
            let me = self.clone();
            return Ok((Box::new(move |m| me.safe(to, m, true, 0, || llm.stream(m, true, 0))), None));
        }
        if let Some(path) = h.strip_prefix("local:") {
            return self.local(path.into(), confirm, status).map(|s| (s, None));
        }
        let think: Stream = {
            let me = self.clone();
            Box::new(move |m| me.safe("server", m, true, 0, || me.llm.stream(m, true, 0)))
        };
        let Some(want) = h.strip_prefix("strata:") else {
            status("Обдумываю");
            return Ok((think, None));
        };
        let before: Vec<String> = self.strata.state(true).map_err(sad)?.loaded.into_iter().map(|l| l.1).collect();
        if before.iter().any(|m| m == want) {
            return Ok((think, self.back.lock().unwrap().0.is_some().then(|| Back(self.clone()))));
        }
        if !confirm("загрузить сложную модель, это минута-две") {
            return Err(Trouble::Refused);
        }
        {
            let mut b = self.back.lock().unwrap();
            if b.0.is_none() {
                b.0 = Some(before.first().cloned().unwrap_or_else(|| self.cfg.read().unwrap().easy.clone()));
            }
        }
        self.swapping.store(true, Ordering::SeqCst);
        let back = Back(self.clone());
        let tell = |t: &str, p: Option<u32>| status(&p.map_or(t.to_string(), |p| format!("{t}: {p}%")));
        self.put_now(want, &tell, stopped).map_err(sad)?;
        Ok((think, Some(back)))
    }

    /// Файл модели на этом компьютере: запустить, если ещё не запущена, и оставить работать.
    fn local(&self, path: PathBuf, confirm: &dyn Fn(&str) -> bool, status: Status) -> Result<Stream, Trouble> {
        let run = match self.light.engine.ready(&path) {
            Some(r) => r,
            None => {
                if !confirm("запустить сложную модель, это может занять минуту") {
                    return Err(Trouble::Refused);
                }
                status("Запускаю сложную модель");
                let Some(p) = (self.light.look)(&path) else { return off("Файл сложной модели не читается. Выберите другую в настройках.") };
                let ctx = self.cfg.read().unwrap().context;
                self.light.engine.start(&path, &p, &(self.light.hardware)(), ctx, Want::Any, &[]).map_err(Trouble::Off)?.0
            }
        };
        status("Обдумываю");
        Ok(Box::new(move |m| run.llm.stream(m, true, 0)))
    }

    fn ask_key(&self) {
        let f = self.on_key.lock().unwrap().clone();
        f();
    }

    fn put_now(&self, model: &str, tell: Tell, stopped: &dyn Fn() -> bool) -> Result<(), StrataError> {
        for left in (0..6).rev() {
            match self.strata.load(model).and_then(|job| self.strata.wait(&job, tell, stopped)) {
                Err(e) if e.busy && left > 0 && !stopped() => std::thread::sleep(self.retry), // дочитывает прошлый ответ
                r => return r,
            }
        }
        Ok(())
    }

    /// Загрузить модель Strata насовсем: кнопкой или при запуске.
    pub fn put(&self, model: &str, tell: Tell, only_if_empty: bool) -> Result<(), StrataError> {
        let _t = self.turn.lock().unwrap();
        if only_if_empty && !self.strata.state(true)?.loaded.is_empty() {
            return Ok(());
        }
        self.back.lock().unwrap().0 = None;
        self.put_now(model, tell, &|| false)
    }

    /// Выгрузить модели Strata: освободить память.
    pub fn drop_strata(&self) -> Result<(), StrataError> {
        let _t = self.turn.lock().unwrap();
        self.back.lock().unwrap().0 = None;
        for (run, _) in self.strata.state(true)?.loaded {
            self.strata.unload(&run)?;
        }
        Ok(())
    }

    /// Перезагрузить модель Strata так, чтобы рядом на видеокарте поместилась модель для команд.
    pub fn make_room(&self, tell: Tell) -> Result<(), StrataError> {
        let _t = self.turn.lock().unwrap();
        let loaded = self.strata.state(true)?.loaded;
        let back = self.back.lock().unwrap().0.take().filter(|b| !b.is_empty()).or(loaded.first().map(|l| l.1.clone()));
        let mut gone = loaded.is_empty();
        let mut free = || -> Result<(), StrataError> {
            for (run, _) in &loaded {
                self.strata.unload(run)?;
                gone = true;
            }
            tell("Запускаю модель для команд", None);
            for left in (0..5).rev() {
                self.light.start(true, true); // видеопамять освобождается не сразу
                if self.light.is() != Is::Full || self.light.engine.closing() {
                    break;
                }
                if left == 0 {
                    self.light.give_up_room();
                } else {
                    std::thread::sleep(self.retry);
                }
            }
            Ok(())
        };
        let r = free();
        if let Some(b) = back.filter(|_| gone) {
            if let Err(e) = self.put_now(&b, tell, &|| false) {
                if !self.light.on() {
                    return Err(e);
                }
                log::warn!("модель Strata не поместилась рядом с моделью для команд");
                self.light.stop(Is::Failed, "Вместе с моделью Strata модель для команд не помещается на видеокарту. Отвечает Strata.", false);
                self.put_now(&b, tell, &|| false)?;
            }
        }
        r
    }

    /// Вернуть прежнюю модель, когда разговор закончился.
    fn return_back(self: Arc<Self>) {
        {
            let mut b = self.back.lock().unwrap();
            if b.0.is_none() || b.1 {
                return;
            }
            b.1 = true;
        }
        std::thread::spawn(move || loop {
            let hold = self.hold.lock().unwrap().clone();
            while hold() {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _t = self.turn.lock().unwrap();
            if hold() {
                continue; // человек успел попросить ещё
            }
            let back = std::mem::take(&mut *self.back.lock().unwrap()).0;
            if let Some(b) = back.filter(|b| !b.is_empty()) {
                if let Err(e) = self.put_now(&b, &|_, _| {}, &|| false) {
                    log::warn!("прежняя модель не вернулась: {}", e.text);
                }
            }
            self.swapping.store(false, Ordering::SeqCst);
            return;
        });
    }
}

/// Пока жив — прежняя модель ждёт; отпустили — вернётся после разговора.
pub struct Back(Arc<Brains>);
impl Drop for Back {
    fn drop(&mut self) {
        self.0.clone().return_back();
    }
}
