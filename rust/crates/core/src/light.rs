//! Модель для голосовых команд: всегда под рукой, отвечает сразу и не ждёт очереди Strata.

use crate::config::Config;
use crate::download::gb;
use crate::engine::{Engine, Eyes, Run, Want};
use crate::estimate::Hardware;
use crate::gguf::Profile;
use crate::llm::Msg;
use crate::strata;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

pub const NAME: &str = "Qwen3.5-4B";
pub const FILE: &str = "Qwen3.5-4B-Q4_K_M.gguf";
/// Своя папка внутри папки Strata: своими она считает только models/<семейство>.
pub const SUBDIR: &str = "VoiceHelper";
/// Контекст для голосовых команд: правила, экран и ответ занимают до 4 тысяч токенов.
pub const CTX: u32 = 8192;
/// токенов запроса в секунду; видеокарта медленнее — значит, памяти на самом деле не хватило
const SLOW: f64 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    New,
    /// файла нет
    None,
    Starting,
    Gpu,
    Cpu,
    /// видеопамять занята
    Full,
    /// видеокарта не подходит, а отвечать есть кому
    Slow,
    /// сервер упал, запустим снова
    Fell,
    Failed,
    /// человек выгрузил сам
    Off,
}

#[derive(Clone)]
struct Now {
    is: Is,
    why: String,
    falls: u32,
    /// видеокарты нет, или модель на ней не пошла: больше не пробуем
    no_card: bool,
    /// места мало и без модели Strata: освобождать её незачем
    no_room: bool,
    run: Option<Arc<Run>>,
}

type Look = Arc<dyn Fn(&Path) -> Option<Profile> + Send + Sync>;

pub struct Light {
    cfg: Arc<RwLock<Config>>,
    pub engine: Arc<Engine>,
    now: Mutex<Now>,
    /// один запуск за раз
    one: Mutex<()>,
    pub ask_strata: Arc<dyn Fn() -> String + Send + Sync>,
    pub warm: Mutex<Arc<dyn Fn() -> Vec<Msg> + Send + Sync>>,
    pub look: Look,
    pub hardware: Arc<dyn Fn() -> Hardware + Send + Sync>,
}

impl Light {
    pub fn new(cfg: Arc<RwLock<Config>>, engine: Arc<Engine>, look: Look, hardware: Arc<dyn Fn() -> Hardware + Send + Sync>) -> Self {
        let now = Now { is: Is::New, why: String::new(), falls: 0, no_card: false, no_room: false, run: None };
        Light { cfg, engine, now: Mutex::new(now), one: Mutex::new(()), ask_strata: Arc::new(String::new), warm: Mutex::new(Arc::new(Vec::new)), look, hardware }
    }

    pub fn is(&self) -> Is {
        self.now.lock().unwrap().is
    }
    pub fn why(&self) -> String {
        self.now.lock().unwrap().why.clone()
    }
    pub fn no_card(&self) -> bool {
        self.now.lock().unwrap().no_card
    }
    pub fn run(&self) -> Option<Arc<Run>> {
        let n = self.now.lock().unwrap();
        matches!(n.is, Is::Gpu | Is::Cpu).then(|| n.run.clone()).flatten()
    }
    pub fn on(&self) -> bool {
        self.run().is_some()
    }

    /// Папка моделей: выбранная здесь, иначе указанная в Strata.
    pub fn base(&self) -> Result<PathBuf, String> {
        let mine = self.cfg.read().unwrap().light_dir.clone();
        // По очереди: Strata спрашиваем, только если папку больше узнать неоткуда.
        let places: [&dyn Fn() -> String; 3] = [&|| mine.clone(), &strata::folder, &|| (self.ask_strata)()];
        for said in places {
            let said = said();
            if !said.is_empty() {
                let p = PathBuf::from(&said);
                return if p.is_dir() { Ok(p) } else { Err(format!("Папки {said} сейчас нет. Подключите диск или выберите другую папку.")) };
            }
        }
        if !cfg!(windows) {
            // На Mac и в Linux Strata нет, и папку моделей подсказать некому: держим их рядом с настройками.
            let p = self.cfg.read().unwrap().home.join("Models");
            return std::fs::create_dir_all(&p).map(|_| p).map_err(|e| format!("Нет доступа к папке моделей: {e}"));
        }
        Err("Не знаю, где хранить модели. Выберите папку в разделе «Модели».".into())
    }

    /// Куда скачивать модели.
    pub fn store(&self) -> Result<PathBuf, String> {
        self.base().map(|b| if b.file_name().is_some_and(|n| n == SUBDIR) { b } else { b.join(SUBDIR) })
    }

    pub fn file(&self) -> Result<PathBuf, String> {
        let chosen = self.cfg.read().unwrap().light_file.clone();
        if chosen.is_empty() { self.store().map(|d| d.join(FILE)) } else { Ok(chosen.into()) }
    }
    pub fn have(&self) -> bool {
        self.file().is_ok_and(|p| p.is_file())
    }
    pub fn name(&self) -> String {
        let chosen = self.cfg.read().unwrap().light_file.clone();
        // Имя нужно окну несколько раз в секунду: диск ради него не трогаем.
        Some(PathBuf::from(if chosen.is_empty() { FILE } else { &chosen })).and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_else(|| NAME.into())
    }

    /// strata_has — в Strata есть модель: отвечать есть кому; alone — её только что выгрузили ради этого места.
    pub fn start(&self, strata_has: bool, alone: bool) {
        let _one = self.one.lock().unwrap();
        if self.on() || self.engine.closing() {
            return;
        }
        self.set(Is::Starting, "", None);
        let (is, why, run) = self.begin(strata_has, alone);
        log::info!("модель для команд: {is:?} {why}");
        self.set(is, &why, run);
    }

    fn set(&self, is: Is, why: &str, run: Option<Arc<Run>>) {
        let mut n = self.now.lock().unwrap();
        (n.is, n.why, n.run) = (is, why.into(), run);
    }

    fn begin(&self, strata_has: bool, alone: bool) -> (Is, String, Option<Arc<Run>>) {
        if let Some(e) = self.engine.lacking() {
            return (Is::Failed, e, None);
        }
        let path = match self.file() {
            Ok(p) => p,
            Err(e) => return (Is::None, e, None),
        };
        if !path.is_file() {
            return (Is::None, String::new(), None);
        }
        let failed = |e: String| (Is::Failed, format!("Модель для команд не запустилась. {e}"), None);
        let Some(profile) = (self.look)(&path) else { return failed("Файл не читается.".into()) };
        let hw = (self.hardware)();
        let eyes = if self.cfg.read().unwrap().has("sight") { crate::extras::sight::beside(&path) } else { None };
        match eyes {
            Some(file) => drop(self.engine.eyes.lock().unwrap().insert(path.clone(), Eyes { file, card: true })),
            None => drop(self.engine.eyes.lock().unwrap().remove(&path)),
        }
        match self.to_card(&path, &profile, &hw, strata_has && !alone) {
            Ok(run) => (Is::Gpu, String::new(), Some(run)),
            Err((why, full)) if strata_has => (if full { Is::Full } else { Is::Slow }, format!("{why} Отвечает Strata."), None),
            Err(_) => {
                let warm = self.warm.lock().unwrap().clone();
                match self.engine.start(&path, &profile, &hw, CTX, Want::Cpu, &warm()) {
                    Ok((run, _)) => (Is::Cpu, String::new(), Some(run)),
                    Err(e) => failed(e),
                }
            }
        }
    }

    /// Запустить на видеокарте; иначе — почему нет и поможет ли освободить место.
    fn to_card(&self, path: &Path, profile: &Profile, hw: &Hardware, crowded: bool) -> Result<Arc<Run>, (String, bool)> {
        const BAD: &str = "Модель для команд не пошла на видеокарте.";
        if self.no_card() {
            return Err((BAD.into(), false));
        }
        let later = |_| ("Видеокарта не ответила, модель для команд пока не запущена.".to_string(), false);
        let exe = self.engine.exe(&|| self.engine.closing()).map_err(|e| (e, false))?;
        let Some(card) = self.engine.card(&exe).map_err(later)? else {
            self.now.lock().unwrap().no_card = true;
            return Err(("Модели для команд нужна видеокарта с Vulkan, а её не видно.".into(), false));
        };
        let need = Engine::need(profile, hw, CTX);
        if (card.free as f64) < need {
            let short = format!("видеопамяти: свободно {} ГБ, нужно {}.", gb(card.free as f64), gb(need));
            let mut n = self.now.lock().unwrap();
            n.no_room |= (card.total as f64) < need;
            return Err(if n.no_room { (format!("Даже без модели Strata мало {short}"), false) } else { (format!("Модели для команд не хватает {short}"), true) });
        }
        if let Some(e) = self.engine.eyes.lock().unwrap().get_mut(path) {
            e.card = card.free as f64 >= need + e.need(); // тесно — снимки разбирает процессор
        }
        let warm = self.warm.lock().unwrap().clone();
        match self.engine.start(path, profile, hw, CTX, Want::Card, &warm()) {
            Ok((run, speed)) if speed >= SLOW || speed == 0.0 => Ok(run),
            Ok((_, speed)) => {
                log::warn!("на видеокарте слишком медленно: {speed:.0} в секунду");
                self.engine.stop(path);
                let mut n = self.now.lock().unwrap();
                if crowded && !n.no_room {
                    // счётчики обещали место, но его, похоже, занимает модель Strata
                    return Err(("Модели для команд тесно на видеокарте: место занимает другая модель.".into(), true));
                }
                n.no_card = true;
                Err((BAD.into(), false))
            }
            Err(e) => {
                self.now.lock().unwrap().no_card = true;
                Err((format!("{BAD} {e}"), false))
            }
        }
    }

    /// Сервер закрылся сам: запомнить, чтобы запустить снова; после трёх раз подряд не настаивать.
    pub fn check(&self) {
        let fallen = self.engine.check();
        let mut n = self.now.lock().unwrap();
        let Some(run) = n.run.clone().filter(|_| matches!(n.is, Is::Gpu | Is::Cpu)) else { return };
        if fallen.contains(&run.path) || run.exited().is_some() {
            n.falls += 1;
            n.run = None;
            if n.falls < 3 {
                (n.is, n.why) = (Is::Fell, String::new());
            } else {
                (n.is, n.why) = (Is::Failed, "Модель для команд несколько раз закрылась сама. Отвечает Strata.".into());
            }
        }
    }

    /// forget — человек выбирает заново: видеокарту тоже проверить заново.
    pub fn stop(&self, is: Is, why: &str, forget: bool) {
        let path = self.now.lock().unwrap().run.take().map(|r| r.path.clone()).or(self.file().ok());
        if let Some(p) = path {
            self.engine.stop(&p);
        }
        let mut n = self.now.lock().unwrap();
        (n.is, n.why, n.falls) = (is, why.into(), 0);
        if forget {
            (n.no_card, n.no_room) = (false, false);
        }
    }

    /// Модель Strata выгрузили, а места всё равно мало.
    pub fn give_up_room(&self) {
        let mut n = self.now.lock().unwrap();
        n.no_room = true;
        n.is = Is::Slow;
        n.why = n.why.replace("Модели для команд не хватает", "Даже без модели Strata мало");
    }
}
