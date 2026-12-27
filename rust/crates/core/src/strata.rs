//! Управление приложением Strata: какие модели есть, загрузить, выгрузить.
//!
//! Приложение слушает только этот компьютер и прямо разрешает команды от локальных программ
//! (app/host/server/request-guard.mjs: «Scripts, curl and the shell … are not browsers»).

use crate::llm::{client, strata_port};
use crate::ru::is;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct StrataError {
    pub text: String,
    /// занята: можно повторить чуть позже
    pub busy: bool,
}
type Res<T> = Result<T, StrataError>;

fn fail<T>(text: &str) -> Res<T> {
    Err(StrataError { text: text.into(), busy: false })
}

/// Ошибка Strata по-русски: её читают вслух. Исходный текст остаётся в журнале.
fn explain(text: &str) -> StrataError {
    log::warn!("Strata: {text}");
    let known: [(&str, bool, &str); 6] = [
        ("took more than", false, "Strata слишком долго загружала модель. Закройте лишние программы и повторите."),
        ("finish or cancel the current", true, "Strata занята другой операцией. Подождите, пока она закончится."),
        ("finish or cancel", true, "Strata ещё отвечает на другой запрос. Повторите через минуту."),
        ("native server running outside", false, "Запущена ещё одна Strata. Закройте её и повторите."),
        ("no space|disk", false, "На диске не хватило места."),
        ("memory|did not fit|vram", false, "Этой модели не хватило памяти. Выберите модель поменьше."),
    ];
    for (p, busy, said) in known {
        if fancy_regex::Regex::new(&format!("(?i){p}")).is_ok_and(|r| is(&r, text)) {
            return StrataError { text: said.into(), busy };
        }
    }
    StrataError { text: "Strata не справилась. Причина написана в её окне и в журнале помощника.".into(), busy: false }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub ready: bool,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub models: Vec<Model>,
    /// номер запуска, id модели
    pub loaded: Vec<(String, String)>,
    /// идущая операция
    pub job: Option<Value>,
    pub jobs: Vec<Value>,
    /// где Strata хранит модели
    pub folder: String,
    /// модель прямо сейчас загружается или выгружается
    pub moving: bool,
}

/// Что происходит и процент, если он известен.
pub fn progress(job: &Value) -> (String, Option<u32>) {
    let d = &job["result"]["install"]["download"];
    let pct = d["percent"].as_f64().map(|p| p as u32);
    if let (Some(p), Some(total)) = (pct, d["total_gb"].as_f64().filter(|t| *t > 0.0)) {
        return (format!("Скачано {:.1} из {total:.1} ГБ", d["done_gb"].as_f64().unwrap_or(0.0)), Some(p));
    }
    let words = match job["kind"].as_str() {
        Some("install") => "Готовлю модель",
        Some("load") => "Загружаю модель в память",
        _ => "Strata занята",
    };
    (words.into(), pct)
}

/// Ответ GET /api/native; лишние и отсутствующие поля не мешают.
pub fn parse(raw: &Value) -> State {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let have = list(&raw["installed"]["models"]);
    let models = have.iter().filter(|m| m["model"].is_string()).map(|m| Model {
        id: s(&m["model"]),
        name: m["model_name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| s(&m["model"])),
        ready: m["ready"] != json!(false) && !m["retired"].as_bool().unwrap_or(!matches!(m["retired"], Value::Null | Value::Bool(false))),
    });
    let runs = list(&raw["instances"]);
    let loaded = runs.iter().filter(|i| i["status"] == "ready").map(|i| (s(&i["id"]), i["model"].as_str().or(i["apiModelId"].as_str()).unwrap_or("").to_string()));
    let jobs = list(&raw["jobs"]);
    State {
        models: models.collect(),
        loaded: loaded.collect(),
        job: jobs.iter().find(|j| j["state"] == "running").cloned(),
        jobs,
        folder: s(&raw["downloadDirectory"]),
        moving: runs.iter().any(|i| i["status"] == "loading" || i["status"] == "unloading"),
    }
}

pub struct Strata {
    http: reqwest::blocking::Client,
    port: Arc<dyn Fn() -> u16 + Send + Sync>,
    /// последний ответ; None — закрыта или ещё не спрашивали
    seen: Mutex<Option<State>>,
}

impl Default for Strata {
    fn default() -> Self {
        Strata::at(strata_port)
    }
}

impl Strata {
    pub fn at(port: impl Fn() -> u16 + Send + Sync + 'static) -> Self {
        Strata { http: client(true, 60), port: Arc::new(port), seen: Mutex::new(None) }
    }

    fn call(&self, body: Option<Value>, path: &str) -> Res<Value> {
        let url = format!("http://127.0.0.1:{}/api/native{path}", (self.port)());
        if crate::engine::nobody(&url) {
            return fail("Strata не отвечает. Откройте её и повторите.");
        }
        let r = match body {
            Some(b) => self.http.post(url).json(&b),
            None => self.http.get(url),
        };
        let Ok(r) = r.send() else { return fail("Strata не отвечает. Откройте её и повторите.") };
        let code = r.status().as_u16();
        let v: Value = r.json().unwrap_or_default();
        if code >= 400 {
            let said = v["error"]["message"].as_str().or(v["error"].as_str()).map(String::from).unwrap_or(code.to_string());
            return Err(explain(&said));
        }
        Ok(v)
    }

    pub fn state(&self, fresh: bool) -> Res<State> {
        let r = self.call(None, if fresh { "?refresh=1" } else { "" }).map(|v| parse(&v));
        *self.seen.lock().unwrap() = r.as_ref().ok().cloned();
        r
    }
    /// Что она ответила в последний раз. Ничего не ждёт: для окна, которое должно открываться сразу.
    pub fn seen(&self) -> Option<State> {
        self.seen.lock().unwrap().clone()
    }

    /// Загрузить скачанную модель вместо текущей; возвращает номер операции.
    pub fn load(&self, model: &str) -> Res<String> {
        let v = self.call(Some(json!({"kind": "load", "args": {"model": model, "multiple": false}})), "/operations")?;
        v["id"].as_str().map(String::from).ok_or_else(|| explain("no operation id"))
    }

    pub fn unload(&self, run: &str) -> Res<()> {
        self.call(Some(json!({})), &format!("/instances/{run}/unload")).map(drop)
    }

    fn cancel(&self, job: &str) -> Res<()> {
        self.call(Some(json!({})), &format!("/operations/{job}/cancel")).map(drop)
    }

    /// Дождаться операции.
    pub fn wait(&self, job: &str, tell: &dyn Fn(&str, Option<u32>), stop: &dyn Fn() -> bool) -> Res<()> {
        let (end, mut missed) = (Instant::now() + Duration::from_secs(900), 0);
        while Instant::now() < end {
            let j = match self.state(false) {
                Ok(s) => s.jobs.into_iter().find(|j| j["id"].as_str() == Some(job)),
                Err(e) => {
                    missed += 1; // занятый компьютер отвечает не сразу
                    if missed > 5 {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            missed = 0;
            let Some(j) = j else { return fail("Strata потеряла эту операцию. Повторите.") };
            match j["state"].as_str() {
                Some("done") => return Ok(()),
                Some("running") => {}
                _ => return match j["error"].as_str() {
                    Some(e) if !e.is_empty() => Err(explain(e)),
                    _ => fail("Операция остановлена."),
                },
            }
            let (text, pct) = progress(&j);
            tell(&text, pct);
            if stop() {
                if let Err(e) = self.cancel(job) {
                    match self.state(true)?.jobs.iter().find(|j| j["id"].as_str() == Some(job)).and_then(|j| j["state"].as_str()) {
                        Some("done") => return Ok(()), // успела закончиться раньше остановки
                        Some("running") => return Err(e),
                        _ => {}
                    }
                }
                // Отменённая загрузка ещё останавливает движок; вторая рядом с ней заняла бы ту же видеопамять.
                let calm = Instant::now() + Duration::from_secs(120);
                while Instant::now() < calm && self.state(false)?.moving {
                    std::thread::sleep(Duration::from_millis(500));
                }
                return fail("Остановлено.");
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        fail("Strata слишком долго не заканчивает операцию.")
    }
}

/// Папка, которую человек указал в Strata для моделей; пусто — не указывал.
pub fn folder() -> String {
    let p = crate::llm::local_app_data().join("Strata").join("app-settings.json");
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    v["data_dir"].as_str().unwrap_or("").to_string()
}
