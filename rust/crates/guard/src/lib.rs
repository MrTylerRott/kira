//! AI Connection Guard: when, where and how a program may talk to external services.
//!
//! The crate knows no service names, no countries and no user interface. A program registers its connections
//! ([`registry`]), sends their traffic through a local door ([`tunnel`]) and lets [`center::Guard`] watch the network.
//! Every connection attempt asks [`state::State`], and [`policy::Rules`] decide. See `docs/guard` for the whole picture.
//!
//! ```no_run
//! use kira_guard::{center::Guard, registry::{self, Link}};
//! registry::set(vec![Link { id: registry::id("my-api"), name: "My API".into(), host: "api.example.com".into(), ..Default::default() }]);
//! let guard = Guard::open(std::path::Path::new("/path/to/settings"));
//! guard.start();
//! guard.edit(|s| { s.rules.on = true; s.rules.blocked = vec!["XX".into()]; }).unwrap();
//! let proxy = kira_guard::way("my-api").unwrap(); // give it to any HTTP client or child process
//! ```

pub mod center;
pub mod geo;
pub mod journal;
pub mod keep;
pub mod meter;
pub mod policy;
pub mod probe;
pub mod profile;
pub mod registry;
pub mod road;
pub mod sim;
pub mod state;
pub mod tunnel;
pub mod upstream;
pub mod watch;

use policy::Verdict;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Дверь этой программы. Внутри None — открыть не удалось, и тогда внешнее закрыто совсем, а не ходит мимо.
static DOOR: OnceLock<Option<Arc<tunnel::Tunnel>>> = OnceLock::new();
/// Сюда никто не отвечает: порт 9 — «выбросить».
const NOWHERE: &str = "http://127.0.0.1:9";
/// Сколько просьба готова подождать, пока закончится проверка сети.
const PATIENCE: Duration = Duration::from_secs(6);

/// Поставить дверь. Делается один раз, до первого внешнего запроса.
pub fn install(door: Option<Arc<tunnel::Tunnel>>) {
    if door.is_none() {
        log::error!("защита подключений не запустилась: внешние подключения недоступны");
    }
    let _ = DOOR.set(door);
}
pub fn door() -> Option<&'static Arc<tunnel::Tunnel>> {
    DOOR.get()?.as_ref()
}
/// Пытались ли поставить дверь: false — программа работает без защиты вовсе (проверки отдельных частей).
pub fn installed() -> bool {
    DOOR.get().is_some()
}
/// Каким путём ходить этому подключению. None — двери в этой программе нет.
pub fn way(id: &str) -> Option<String> {
    DOOR.get().map(|d| d.as_ref().map_or(NOWHERE.into(), |d| d.url(id)))
}
/// Чужой программе — тот же путь: переменные понимает и она, и всё, что она запустит.
pub fn dress(c: &mut Command, id: &str) {
    let Some(url) = way(id) else { return };
    for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        c.env(k, &url);
    }
    // Исключений нет: иначе часть запросов пошла бы мимо.
    c.env_remove("NO_PROXY").env_remove("no_proxy");
}
/// Почему подключение сейчас закрыто; None — открыто или защиты нет.
pub fn shut(id: &str) -> Option<Verdict> {
    let v = door()?.state().ask(id).0;
    (!v.allow).then_some(v)
}
/// Можно ли начинать. Идёт проверка — немного подождём её.
///
/// Это вежливость, а не защита: не пускает дверь. Здесь просьбу лишь не собирают зря и объясняют, в чём дело.
pub fn permit(id: &str) -> Result<(), Verdict> {
    let Some(d) = door() else { return if installed() { Err(Verdict::no(policy::Status::Error, false)) } else { Ok(()) } };
    let mut v = d.state().ask(id).0;
    if !v.allow && v.status.busy() {
        if let Some(g) = center::here() {
            g.want();
        }
        d.state().wait(PATIENCE);
        v = d.state().ask(id).0;
    }
    if v.allow {
        return Ok(());
    }
    if let Some(g) = center::here() {
        g.prevented(id, &v);
    }
    Err(v)
}
