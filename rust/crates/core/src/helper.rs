//! Помощник Claude: официальная программа Anthropic, через которую подписка Claude работает в других приложениях.
//!
//! Anthropic не разрешает чужим программам самим входить в Claude и хранить вход у себя, поэтому просьбы идут через её
//! неизменённую программу Claude Code. Ставить её руками не нужно: Кира скачивает её с сайта Anthropic в свою папку,
//! сверяет контрольную сумму и открывает вход в браузере. Стоит на компьютере своя — берётся она.
//!
//! Второй способ — долгий токен из `claude setup-token`: человек вставляет его сам, а Кира передаёт той же программе через
//! CLAUDE_CODE_OAUTH_TOKEN. Хранится он зашифрованным, в журнал и окно не попадает.

use crate::cloud::Seal;
use crate::download::{fetch_by, hash, Stop};
use crate::engine::quiet;
use crate::extras::store::now;
use serde::Serialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const HOST: &str = "https://downloads.claude.ai/claude-code-releases";
const OLD: &str = "Вход в Claude устарел. Войдите ещё раз.";
const BAD: &str = "Claude не принял этот токен. Создайте новый командой claude setup-token и вставьте его целиком.";
const FADED: &str = "Токен Claude больше не действует. Вставьте новый или нажмите «Войти».";
const PAID: &str = "Claude Code на этом компьютере вошёл по платному ключу. После «Войти» он перейдёт на вашу подписку.";
const FAILED: &str = "Войти не получилось. Повторите.";
const PATIENCE: Duration = Duration::from_secs(900);
/// Файл с зашифрованным токеном.
const KEPT: &str = "token.bin";
/// Метка: этот токен Claude уже отверг. Без неё после перезапуска он снова казался бы годным.
const DEAD: &str = "token.dead";
/// Старее этой не ставим: список версий на сайте не подписан, и подменить в нём можно только номер.
const LEAST: (u32, u32, u32) = (2, 1, 358);
/// Через сколько искать новую версию своей копии.
const FRESH: i64 = 7 * 86_400;

/// Что известно о подписке Claude.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Seen {
    /// "" — ещё не спрашивали, out — не вошёл, in — вошёл
    pub state: &'static str,
    /// программа уже есть, скачивать не придётся
    pub have: bool,
    pub plan: String,
    /// скачивается: сколько процентов
    pub load: Option<u8>,
    /// человек сейчас входит в браузере
    pub waiting: bool,
    /// страница входа. В окно не уходит: там только page — есть ли что открыть
    #[serde(skip)]
    pub url: String,
    pub page: bool,
    pub why: String,
    /// подключено по токену, а не входом в браузере
    pub token: bool,
    /// вставленный токен проверяется
    pub trying: bool,
    /// можно ли в этой сборке подключиться по токену
    pub tokens: bool,
}

/// Входит ли в эту сборку вход по токену. В сборку для всех — нет: хранить такие токены сторонним программам нельзя.
pub const TOKENS: bool = cfg!(feature = "claude-token");
const NOT_HERE: &str = "Вход по токену в эту сборку Киры не входит. Нажмите «Войти»: вход пройдёт на странице Anthropic.";

pub struct Helper {
    home: PathBuf,
    token: Mutex<String>,
    seal: Seal,
    exe: Mutex<Option<PathBuf>>,
    looked: Mutex<Option<Instant>>,
    seen: Mutex<Seen>,
    /// номер начатого входа: другой или 0 — этот уже не нужен
    turn: AtomicU64,
    child: Mutex<Option<Child>>,
    /// сохранение входа и отмена — друг за другом, а не вместе
    gate: Mutex<()>,
    /// сколько раз менялся вход: открытое заранее под прежним больше не годится
    age: AtomicU64,
    /// установленная человеком программа слишком старая
    skip: AtomicBool,
    pub on_change: Mutex<Arc<dyn Fn() + Send + Sync>>,
    me: Weak<Helper>,
}

/// Какая сборка нужна этому компьютеру.
fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", _) => "darwin-x64",
        ("windows", "aarch64") => "win32-arm64",
        ("windows", _) => "win32-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}
const NAME: &str = if cfg!(windows) { "claude.exe" } else { "claude" };

/// 2.1.358 -> (2, 1, 358): сравнивать надо числа, а не буквы.
fn number(v: &str) -> Option<(u32, u32, u32)> {
    let mut p = v.trim().splitn(3, '.').map(|x| x.parse().ok());
    Some((p.next()??, p.next()??, p.next()??))
}

/// Строки программы по одной. Ждать их можно с пределом: в Windows дочерний node держит вывод и после смерти обёртки .cmd.
fn listen(out: Option<std::process::ChildStdout>) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || out.into_iter().flat_map(|o| BufReader::new(o.take(4 << 20)).lines().map_while(Result::ok)).all(|l| tx.send(l).is_ok()));
    rx
}

/// С ключом в окружении программа брала бы деньги по счётчику, а не по подписке. Сама себя пусть не обновляет: за этим следит Кира.
pub fn clean(c: &mut Command, exe: &Path) {
    for (k, _) in std::env::vars_os() {
        let n = k.to_string_lossy();
        // Где лежит Git Bash, человек с Windows указывает сам: без этого программа у него может не запуститься.
        if n.starts_with("ANTHROPIC_") || (n.starts_with("CLAUDE_CODE_") && n != "CLAUDE_CODE_GIT_BASH_PATH") || n == "CLAUDECODE" {
            c.env_remove(&k);
        }
    }
    c.env("DISABLE_AUTOUPDATER", "1");
    crate::guard::dress(c, "claude-plan");
    // Поставленному через npm нужен node, а он лежит рядом с ним.
    if let Some(dir) = exe.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let all = std::iter::once(dir.to_path_buf()).chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from)).chain(std::env::split_paths(&path));
        if let Ok(p) = std::env::join_paths(all) {
            c.env("PATH", p);
        }
    }
    quiet(c);
}

/// Где Claude Code бывает установлен. Программа, открытая из Finder, не видит PATH терминала.
fn places() -> Vec<PathBuf> {
    let home = crate::files::home();
    let mut out: Vec<PathBuf> = std::env::var_os("KIRA_CLAUDE").map(PathBuf::from).into_iter().collect();
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut dirs: Vec<PathBuf> = [".local/bin", ".claude/local", ".claude/bin", ".npm-global/bin", "Library/pnpm", ".bun/bin", ".volta/bin", "AppData/Roaming/npm"].iter().map(|d| home.join(d)).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    out.extend(dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))));
    // nvm держит программы в папке своей версии node.
    let nvm = home.join(".nvm/versions/node");
    out.extend(std::fs::read_dir(nvm).into_iter().flatten().flatten().map(|e| e.path().join("bin/claude")));
    out
}

impl Helper {
    pub fn new(home: &Path, seal: Seal, unseal: Seal) -> Arc<Self> {
        let home = home.join("claude-code");
        // Токен от личной сборки не читаем и не стираем: вернувшись к ней, человек найдёт его на месте.
        let kept = home.join(KEPT).is_file();
        let token = std::fs::read(home.join(KEPT)).ok().filter(|_| TOKENS).and_then(|b| unseal("claude-token", &b).inspect_err(|e| log::warn!("токен Claude не прочитан: {e}")).ok()).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        let seen = if !token.is_empty() && home.join(DEAD).exists() { Seen { state: "out", why: FADED.into(), ..Default::default() } } else if kept && !TOKENS { Seen { why: NOT_HERE.into(), ..Default::default() } } else { Seen::default() };
        Arc::new_cyclic(|me| Helper { home, token: Mutex::new(token), seal, gate: Default::default(), age: Default::default(), skip: Default::default(), exe: Default::default(), looked: Default::default(), seen: Mutex::new(seen), turn: AtomicU64::new(0), child: Default::default(), on_change: Mutex::new(Arc::new(|| {})), me: me.clone() })
    }
    fn changed(&self) {
        let f = self.on_change.lock().unwrap().clone();
        f();
    }
    fn edit(&self, f: impl FnOnce(&mut Seen)) {
        f(&mut self.seen.lock().unwrap());
        self.changed();
    }
    pub fn seen(&self) -> Seen {
        Seen { tokens: TOKENS, have: self.exe().is_some(), token: !self.token.lock().unwrap().is_empty(), ..{ let mut s = self.seen.lock().unwrap().clone(); s.page = !s.url.is_empty(); s } }
    }
    /// Можно ли спрашивать: программа есть и вход не отвергнут.
    pub fn ready(&self) -> bool {
        self.exe().is_some() && self.seen.lock().unwrap().state != "out"
    }
    /// Ещё не знаем, выполнен ли вход.
    pub fn due(&self) -> bool {
        let s = self.seen.lock().unwrap();
        s.state.is_empty() || (s.state == "out" && s.load.is_none() && !s.waiting && s.why.is_empty() && !s.have && self.exe().is_some())
    }

    /// Подготовить запуск: токен, если он есть, — только этой программе и только через её окружение.
    pub fn dress(&self, c: &mut Command, exe: &Path) {
        clean(c, exe);
        let t = self.token.lock().unwrap();
        if !t.is_empty() {
            c.env("CLAUDE_CODE_OAUTH_TOKEN", &*t);
        }
    }
    fn keep(&self, t: &str) -> Result<(), String> {
        let file = self.home_made().join(KEPT);
        if t.is_empty() {
            crate::cloud::wipe(self.seal, "claude-token", &file).map_err(|e| format!("Токен не удалился: {e}"))?;
        } else {
            crate::extras::store::write(&file.with_extension("tmp"), &file, &(self.seal)("claude-token", t.as_bytes())?).map_err(|e| format!("Не получилось сохранить: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
            }
        }
        let _ = std::fs::remove_file(self.home.join(DEAD));
        *self.token.lock().unwrap() = t.into();
        self.age.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    /// Работает ли копия, которую скачала сама Кира.
    pub fn have_own(&self) -> bool {
        self.exe().is_some_and(|e| e.starts_with(&self.home))
    }
    pub fn age(&self) -> u64 {
        self.age.load(Ordering::SeqCst)
    }
    /// Сохранить вход, если его не отменили. None — отменили или начали другой.
    fn settle(&self, no: u64, r: Result<(), String>, t: &str) -> Option<Result<(), String>> {
        let _one = self.gate.lock().unwrap();
        self.turn.compare_exchange(no, 0, Ordering::SeqCst, Ordering::SeqCst).ok()?;
        Some(r.and_then(|_| self.keep(t)))
    }
    /// Подключить по вставленному токену. Сохраняется, только если Claude по нему ответил.
    pub fn use_token(&self, text: &str) -> Result<(), String> {
        if !TOKENS {
            return Err(NOT_HERE.into());
        }
        // Терминал переносит длинную строку, и вместе с ней копируются переводы строк.
        let t: String = text.split_whitespace().collect();
        if t.starts_with("sk-ant-api") {
            return Err("Это ключ API, а не токен подписки. Вставьте его в разделе «Модели», вкладка «Через интернет», поставщик Claude.".into());
        }
        if !t.starts_with("sk-ant-oat") || !(40..1000).contains(&t.len()) || !t.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
            return Err("Это не похоже на токен Claude. Он начинается с sk-ant-oat01- и копируется целиком.".into());
        }
        let me = self.me.upgrade().ok_or("Программа закрывается.")?;
        self.stop();
        let no = self.begin();
        self.edit(|s| (s.trying, s.why) = (true, String::new()));
        std::thread::spawn(move || {
            let r = me.bring(no).and_then(|exe| me.try_token(&exe, &t, no));
            let Some(r) = me.settle(no, r, &t) else { return };
            log::info!("токен Claude: {}", r.as_ref().map_or_else(String::as_str, |_| "принят"));
            me.edit(|s| {
                (s.trying, s.load) = (false, None);
                match r {
                    Ok(()) => (s.state, s.plan, s.why) = ("in", String::new(), String::new()),
                    // Прежний вход, если был, остаётся в силе.
                    Err(e) => s.why = e,
                }
            });
        });
        Ok(())
    }
    /// Команда проверки входа верит любому токену, даже выдуманному. Поэтому спрашиваем по-настоящему, но совсем коротко.
    fn try_token(&self, exe: &Path, t: &str, no: u64) -> Result<(), String> {
        let mut c = Command::new(exe);
        clean(&mut c, exe);
        c.env("CLAUDE_CODE_OAUTH_TOKEN", t).current_dir(self.home_made())
            .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--disable-slash-commands", "--no-session-persistence", "--model", "claude-haiku-5-5", "--effort", "low"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| format!("Программа Claude не запускается: {e}"))?;
        let ask = serde_json::json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "Ответь одним словом: да"}]}});
        if let Some(mut i) = child.stdin.take() {
            let _ = writeln!(i, "{ask}");
        }
        let lines = listen(child.stdout.take());
        // «Отменить» закрывает и эту программу.
        *self.child.lock().unwrap() = Some(child);
        let (end, mut found) = (Instant::now() + Duration::from_secs(90), None);
        while found.is_none() && self.on(no) && Instant::now() < end {
            match lines.recv_timeout(Duration::from_millis(200)) {
                Ok(l) => found = serde_json::from_str::<Value>(&l).ok().filter(|v| v["type"] == "result"),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        if self.on(no) {
            if let Some(mut c) = self.child.lock().unwrap().take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        let v = found.ok_or("Claude не ответил. Проверьте интернет и повторите.")?;
        if v["is_error"] != true {
            return Ok(());
        }
        let said = v["result"].as_str().unwrap_or("");
        // Слова ошибки человеку и журналу не показываем: в них может оказаться кусок токена.
        Err(match v["api_error_status"].as_u64() {
            Some(401 | 403) => BAD.into(),
            _ if said.contains("401") || said.to_lowercase().contains("authenticate") => BAD.into(),
            Some(429) => "Лимит подписки Claude исчерпан, и проверить токен сейчас нельзя. Повторите, когда лимит откроется.".into(),
            _ => "Claude не ответил. Проверьте интернет и повторите.".into(),
        })
    }
    /// Забыть токен. Дальше действует вход в браузере, если он выполнен.
    pub fn forget(&self) -> Result<(), String> {
        self.stop();
        self.keep("")?;
        self.edit(|s| (s.state, s.why) = ("", String::new()));
        self.look();
        Ok(())
    }

    /// Свои копии, новые в конце.
    fn own(&self) -> Vec<((u32, u32, u32), PathBuf)> {
        let mut v: Vec<_> = std::fs::read_dir(&self.home).into_iter().flatten().flatten().filter_map(|e| Some((number(&e.file_name().to_string_lossy())?, e.path().join(NAME)))).filter(|x| x.1.is_file()).collect();
        v.sort();
        v
    }
    /// Путь к программе; если её нет, обход папок повторяется не чаще раза в полминуты.
    pub fn exe(&self) -> Option<PathBuf> {
        let mut e = self.exe.lock().unwrap();
        if e.as_ref().is_none_or(|p| !p.is_file()) {
            let mut looked = self.looked.lock().unwrap();
            if e.is_some() || looked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                *e = places().into_iter().find(|p| p.is_file() && !self.skip.load(Ordering::SeqCst)).or_else(|| self.own().pop().map(|x| x.1));
                *looked = Some(Instant::now());
            }
        }
        e.clone()
    }
    /// Искать заново прямо сейчас.
    pub fn search(&self) {
        *self.exe.lock().unwrap() = None;
        *self.looked.lock().unwrap() = None;
    }

    /// Спросить у программы, выполнен ли вход.
    pub fn look(&self) {
        let (state, plan, note) = match self.exe() {
            None => ("out", String::new(), ""),
            // Годен ли токен, видно только по ответу: отказ запомнит lost.
            Some(_) if !self.token.lock().unwrap().is_empty() => (if self.seen.lock().unwrap().why == FADED { "out" } else { "in" }, String::new(), ""),
            Some(exe) => self.status(&exe),
        };
        let have = self.exe().is_some();
        self.edit(|s| {
            (s.state, s.plan, s.have) = (state, plan, have);
            if state == "in" || s.why == PAID {
                s.why.clear();
            }
            if s.why.is_empty() {
                s.why = note.into();
            }
        });
    }
    /// Вошла ли, какой план и что об этом сказать.
    fn status(&self, exe: &Path) -> (&'static str, String, &'static str) {
        // Без токена: он сказал бы «вошла» в любом случае.
        let mut c = Command::new(exe);
        clean(&mut c, exe);
        c.args(["auth", "status", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut child) = c.spawn() else { return ("out", String::new(), "") };
        let lines = listen(child.stdout.take());
        let end = Instant::now() + Duration::from_secs(40);
        let mut said = String::new();
        while let Ok(l) = lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
            said += &l;
        }
        let _ = child.kill();
        let _ = child.wait();
        let v: Value = serde_json::from_str(said.trim()).unwrap_or_default();
        // Чужая старая версия этого вопроса не знает: вместо неё возьмём свою.
        if v["loggedIn"].is_null() && !exe.starts_with(&self.home) {
            log::info!("установленная программа Claude не подходит: слишком старая");
            self.skip.store(true, Ordering::SeqCst);
            self.search();
        }
        // Вход по ключу Console платный по счётчику: за подписку его не считаем. Непонятный ответ — тоже не вход.
        match (v["loggedIn"] == true, v["authMethod"].as_str().unwrap_or("")) {
            (true, "claude.ai") => ("in", v["subscriptionType"].as_str().unwrap_or("").into(), ""),
            (true, "api_key" | "api_key_helper") => ("out", String::new(), PAID),
            _ => ("out", String::new(), ""),
        }
    }
    /// Ответила, что вход не выполнен.
    pub fn lost(&self) {
        let why = if self.token.lock().unwrap().is_empty() {
            OLD
        } else {
            let _ = std::fs::write(self.home_made().join(DEAD), "");
            FADED
        };
        self.edit(|s| (s.state, s.why) = ("out", why.into()));
    }

    /// Ответила: значит, вход есть, даже если выполнен не через Киру.
    pub fn works(&self) {
        if self.seen.lock().unwrap().state != "in" {
            let _ = std::fs::remove_file(self.home.join(DEAD));
            self.edit(|s| (s.state, s.why) = ("in", String::new()));
        }
    }

    /// Войти: скачать программу, если её нет, и открыть страницу Claude в браузере. Идёт в отдельном потоке.
    pub fn login(&self) {
        let Some(me) = self.me.upgrade() else { return };
        self.stop();
        // Вход устарел: слову программы «я вошла» больше не верим.
        let old = self.seen.lock().unwrap().why == OLD;
        let no = self.begin();
        self.edit(|s| (s.waiting, s.load, s.why, s.url) = (false, None, String::new(), String::new()));
        std::thread::spawn(move || {
            let r = me.enter(no, old);
            // Вошёл в браузере — токен больше не нужен и мешать не должен.
            let Some(r) = me.settle(no, r, "") else { return };
            let state = if r.is_ok() { "in" } else { me.seen.lock().unwrap().state };
            log::info!("вход в Claude: {}", r.as_ref().map_or_else(String::as_str, |_| "выполнен"));
            me.edit(|s| (s.state, s.waiting, s.load, s.url, s.why) = (state, false, None, String::new(), r.err().unwrap_or_default()));
            if state == "in" {
                me.look(); // какой план
            }
        });
    }
    fn begin(&self) -> u64 {
        let no = now() as u64 ^ rand::random::<u64>() | 1;
        self.turn.store(no, Ordering::SeqCst);
        no
    }
    pub fn stop(&self) {
        {
            let _one = self.gate.lock().unwrap();
            self.turn.store(0, Ordering::SeqCst);
        }
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.edit(|s| (s.waiting, s.load, s.url, s.trying) = (false, None, String::new(), false));
    }
    fn on(&self, no: u64) -> bool {
        self.turn.load(Ordering::SeqCst) == no
    }

    /// Программа на этом компьютере; нет её — скачать.
    fn bring(&self, no: u64) -> Result<PathBuf, String> {
        self.search();
        match self.exe() {
            Some(e) => Ok(e),
            None => {
                self.edit(|s| s.load = Some(0));
                let last = AtomicU64::new(0);
                self.get(&|p| if last.swap(p, Ordering::SeqCst) != p && self.on(no) { self.edit(|s| s.load = Some(p as u8)) }, &|| !self.on(no))?;
                self.search();
                self.edit(|s| s.load = None);
                self.exe().ok_or("Скачанный файл пропал. Возможно, его убрал антивирус.".into())
            }
        }
    }
    fn enter(&self, no: u64, old: bool) -> Result<(), String> {
        let exe = self.bring(no)?;
        // Вход мог быть выполнен раньше.
        if !old && self.status(&exe).0 == "in" {
            return Ok(());
        }
        let mut c = Command::new(&exe);
        clean(&mut c, &exe);
        // Ввод держим открытым: без него программа не ждёт человека.
        let mut child = c.args(["auth", "login", "--claudeai"]).current_dir(self.home_made()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("Claude Code не запускается: {e}"))?;
        let (_input, out) = (child.stdin.take(), child.stdout.take());
        *self.child.lock().unwrap() = Some(child);
        self.edit(|s| s.waiting = true);
        let me = self.me.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out.into_iter().next()?).lines().map_while(Result::ok) {
                let me = me.upgrade()?;
                if let Some(at) = line.find("https://").filter(|_| me.on(no)) {
                    let url: String = line[at..].split_whitespace().next()?.into();
                    me.edit(|s| s.url = url);
                }
            }
            Some(())
        });
        let end = Instant::now() + PATIENCE;
        loop {
            if !self.on(no) {
                return Err(FAILED.into());
            }
            match self.child.lock().unwrap().as_mut().map(Child::try_wait) {
                Some(Ok(None)) => {}
                Some(Ok(Some(_))) => break,
                _ => return Err(FAILED.into()),
            }
            if Instant::now() > end {
                return Err("Вход не завершён. Нажмите «Войти» ещё раз.".into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        *self.child.lock().unwrap() = None;
        if self.status(&exe).0 == "in" { Ok(()) } else { Err(FAILED.into()) }
    }
    fn home_made(&self) -> PathBuf {
        let _ = std::fs::create_dir_all(&self.home);
        self.home.clone()
    }

    /// Скачать последнюю версию в свою папку. tell — проценты.
    fn get(&self, tell: &dyn Fn(u64), stop: &dyn Fn() -> bool) -> Result<(), String> {
        // 32-разрядная Кира на 64-разрядной Windows запустит и обычный Claude Code, а на самой 32-разрядной запускать нечего.
        if cfg!(all(windows, target_arch = "x86")) && std::env::var_os("PROCESSOR_ARCHITEW6432").is_none() {
            return Err("Claude Code для 32-разрядной Windows не выпускают. Выберите модель через интернет.".into());
        }
        let base = std::env::var("KIRA_CLAUDE_HOST").ok().filter(|u| u.starts_with("http://127.0.0.1:")).unwrap_or(HOST.into());
        let http = crate::llm::cloudy("claude-plan", &base, 30);
        // Свой ключ подписи — только для проверки на своём же сервере.
        let key = std::env::var("KIRA_CLAUDE_KEY").ok().filter(|_| base != HOST).unwrap_or(crate::pgp::ANTHROPIC.into());
        crate::guard::permit("claude-plan").map_err(|e| e.text())?;
        let ask = |path: &str| -> Result<String, String> {
            let r = http.get(format!("{base}/{path}")).send().map_err(|_| "Нет связи с сайтом Claude. Проверьте интернет.".to_string())?;
            match r.status().as_u16() {
                200 => r.text().map_err(|_| "Нет связи с сайтом Claude. Проверьте интернет.".into()),
                403 | 451 => Err("Сайт Claude не отдаёт программу. Скорее всего, Claude не работает в вашей стране.".into()),
                c => Err(format!("Сайт Claude ответил ошибкой {c}. Повторите позже.")),
            }
        };
        let odd = || "Сайт Claude ответил непонятно. Повторите позже.".to_string();
        let v = ask("latest")?.trim().to_string();
        let n = number(&v).ok_or_else(odd)?;
        if base == HOST && n < LEAST {
            log::error!("сайт предлагает старую версию {v}");
            return Err(odd());
        }
        if self.own().last().is_some_and(|x| x.0 >= n) {
            self.mark();
            return Ok(());
        }
        let read = |name: &str| -> Result<(String, u64), String> {
            let text = ask(&format!("{v}/{name}"))?;
            // Сумма с того же сервера, что и файл, сама ничего не доказывает: список должна подписать Anthropic.
            if !crate::pgp::signed(text.as_bytes(), &ask(&format!("{v}/{name}.sig"))?, &key) {
                log::error!("подпись {name} версии {v} не сошлась");
                return Err("Подпись Anthropic не сошлась, поэтому Claude Code не установлен. Если это повторится, обновите Киру.".into());
            }
            let m: Value = serde_json::from_str(&text).map_err(|_| odd())?;
            if m["version"] != v {
                return Err(odd());
            }
            let p = &m["platforms"][platform()];
            let sum = p["checksum"].as_str().filter(|c| c.len() == 64 && c.chars().all(|x| x.is_ascii_hexdigit())).ok_or_else(odd)?;
            Ok((sum.into(), p["size"].as_u64().ok_or_else(odd)?))
        };
        let ((sum, size), (zsum, zsize)) = (read("manifest.json")?, read("manifest.zst.json")?);
        let dir = self.home_made().join(&v);
        let (to, zip) = (dir.join(NAME), dir.join(format!("{NAME}.zst")));
        let words = |e: Stop| match e { Stop::Paused => "Остановлено.".to_string(), Stop::Failed(s) => s };
        fetch_by((base == HOST).then_some("claude-plan"), &format!("{base}/{v}/{}/{NAME}.zst", platform()), &zip, zsize, &zsum, &|got, all| tell(got * 95 / all.max(1)), stop).map_err(words)?;
        let bad = |e: std::io::Error| format!("Не получилось распаковать Claude Code: {e}");
        let raw = dir.join("unpacked");
        {
            let mut out = std::fs::File::create(&raw).map_err(bad)?;
            // Больше обещанного не распаковываем.
            let mut from = zstd::stream::read::Decoder::new(std::fs::File::open(&zip).map_err(bad)?).map_err(bad)?.take(size + 1);
            std::io::copy(&mut from, &mut out).map_err(bad)?;
            out.sync_all().map_err(bad)?;
        }
        let _ = std::fs::remove_file(&zip);
        if hash(&raw, stop).map_err(bad)?.as_deref() != Some(&sum) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err("Скачанный файл не совпал с контрольной суммой. Повторите.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&raw, std::fs::Permissions::from_mode(0o755)).map_err(bad)?;
        }
        std::fs::rename(&raw, &to).map_err(bad)?;
        self.mark();
        log::info!("программа Claude {v} скачана");
        tell(100);
        Ok(())
    }
    fn mark(&self) {
        let _ = std::fs::write(self.home.join("checked"), now().to_string());
    }

    /// Своя копия сама не обновляется: раз в неделю берём новую, старые убираем.
    pub fn tend(&self) {
        let own = self.own();
        let Some(last) = own.last() else { return };
        // Работающую в Windows не удалить: уйдёт в следующий раз.
        for old in &own[..own.len() - 1] {
            if self.exe().as_ref() != Some(&old.1) {
                let _ = old.1.parent().map(std::fs::remove_dir_all);
            }
        }
        if self.exe().as_ref() != Some(&last.1) {
            return; // человек поставил свою
        }
        let at = std::fs::read_to_string(self.home.join("checked")).ok().and_then(|t| t.trim().parse::<i64>().ok()).unwrap_or(0);
        if now() - at < FRESH {
            return;
        }
        self.mark();
        if let Some(me) = self.me.upgrade() {
            std::thread::spawn(move || match me.get(&|_| {}, &|| false) {
                Ok(()) => me.search(),
                Err(e) => log::warn!("новая версия программы Claude не скачалась: {e}"),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(number("2.1.358") > number("2.1.99"));
        assert!(number("<html>").is_none() && number("2.1").is_none() && number("checked").is_none());
    }
}
