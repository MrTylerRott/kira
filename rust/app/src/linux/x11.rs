//! X11: список окон, их место, настоящие мышь и клавиатура. В Wayland ничего этого программам не дают.

use kira_core::screen::{Res, Shot};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

pub const WAYLAND: &str = "В сеансе Wayland система не разрешает программам нажимать клавиши, двигать мышь и управлять чужими окнами. Выйдите и на экране входа выберите сеанс Xorg (X11).";

pub struct X {
    c: RustConnection,
    root: Window,
    names: Mutex<HashMap<String, Atom>>,
    /// Мышь и клавиатура одни на всех: печать и сочетания не должны перемешаться.
    input: Mutex<()>,
}

#[derive(Clone, Debug, Default)]
pub struct Win {
    pub id: u32,
    pub pid: u32,
    pub title: String,
    pub class: String,
    pub hidden: bool,
}

pub fn wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland") || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|w| !w.is_empty())
}

/// Связь с X11; ошибка — словами для человека.
pub fn x() -> Res<&'static X> {
    static ONE: OnceLock<Option<X>> = OnceLock::new();
    if wayland() {
        return Err(WAYLAND.into());
    }
    ONE.get_or_init(|| {
        let (c, n) = x11rb::connect(None).inspect_err(|e| log::warn!("X11: {e}")).ok()?;
        let root = c.setup().roots[n].root;
        Some(X { c, root, names: Default::default(), input: Default::default() })
    }).as_ref().ok_or_else(|| "Нет связи с экраном: программа запущена без рабочего стола.".into())
}

fn bad<E: std::fmt::Display>(e: E) -> String {
    log::warn!("X11: {e}");
    "Система не приняла ввод.".into()
}

impl X {
    fn atom(&self, name: &str) -> Atom {
        if let Some(a) = self.names.lock().unwrap().get(name) {
            return *a;
        }
        let a = self.c.intern_atom(false, name.as_bytes()).ok().and_then(|c| c.reply().ok()).map_or(0, |r| r.atom);
        self.names.lock().unwrap().insert(name.into(), a);
        a
    }
    fn raw(&self, w: Window, name: &str) -> Option<GetPropertyReply> {
        self.c.get_property(false, w, self.atom(name), AtomEnum::ANY, 0, 1 << 16).ok()?.reply().ok().filter(|r| r.format != 0)
    }
    fn nums(&self, w: Window, name: &str) -> Vec<u32> {
        self.raw(w, name).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }
    fn text(&self, w: Window, name: &str) -> String {
        self.raw(w, name).map(|r| String::from_utf8_lossy(&r.value).into_owned()).unwrap_or_default()
    }

    // -- окна -------------------------------------------------------------------------------------

    pub fn win(&self, id: Window) -> Option<Win> {
        self.c.get_window_attributes(id).ok()?.reply().ok()?;
        let title = Some(self.text(id, "_NET_WM_NAME")).filter(|t| !t.is_empty()).unwrap_or_else(|| self.text(id, "WM_NAME"));
        // Две строки подряд: имя и класс программы.
        let class = self.text(id, "WM_CLASS").split('\0').nth(1).unwrap_or("").to_lowercase();
        Some(Win { id, pid: self.nums(id, "_NET_WM_PID").first().copied().unwrap_or(0), title, class, hidden: self.nums(id, "_NET_WM_STATE").contains(&self.atom("_NET_WM_STATE_HIDDEN")) })
    }
    /// Обычные окна сверху вниз, вместе со своими.
    pub fn all(&self) -> Vec<Win> {
        let mut ids = self.nums(self.root, "_NET_CLIENT_LIST_STACKING");
        if ids.is_empty() {
            ids = self.nums(self.root, "_NET_CLIENT_LIST");
        }
        let plain = ["_NET_WM_WINDOW_TYPE_NORMAL", "_NET_WM_WINDOW_TYPE_DIALOG", "_NET_WM_WINDOW_TYPE_UTILITY"].map(|n| self.atom(n));
        ids.into_iter().rev().filter(|w| {
            let kinds = self.nums(*w, "_NET_WM_WINDOW_TYPE");
            kinds.is_empty() || kinds.iter().any(|k| plain.contains(k))
        }).filter_map(|w| self.win(w)).collect()
    }
    /// Окна других программ.
    pub fn windows(&self) -> Vec<Win> {
        self.all().into_iter().filter(|w| w.pid != std::process::id()).collect()
    }
    pub fn active(&self) -> u32 {
        self.nums(self.root, "_NET_ACTIVE_WINDOW").first().copied().unwrap_or(0)
    }
    /// Окно человека: своё пропускаем.
    pub fn front(&self) -> Option<Win> {
        let (all, on) = (self.windows(), self.active());
        all.iter().find(|w| w.id == on).or_else(|| all.iter().find(|w| !w.hidden)).cloned()
    }
    pub fn dialog(&self, w: u32) -> bool {
        self.nums(w, "_NET_WM_WINDOW_TYPE").contains(&self.atom("_NET_WM_WINDOW_TYPE_DIALOG"))
    }
    pub fn has(&self, w: u32, state: &str) -> bool {
        self.nums(w, "_NET_WM_STATE").contains(&self.atom(state))
    }

    /// Просьба к диспетчеру окон.
    fn ask(&self, w: Window, what: &str, data: [u32; 5]) -> Res<()> {
        let e = ClientMessageEvent::new(32, w, self.atom(what), data);
        self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e).map_err(bad)?;
        self.c.flush().map_err(bad)
    }
    pub fn state(&self, w: u32, on: bool, names: [&str; 2]) -> Res<()> {
        self.ask(w, "_NET_WM_STATE", [on as u32, self.atom(names[0]), self.atom(names[1]), 2, 0])
    }
    pub fn maximize(&self, w: u32, on: bool) -> Res<()> {
        self.state(w, on, ["_NET_WM_STATE_MAXIMIZED_VERT", "_NET_WM_STATE_MAXIMIZED_HORZ"])
    }
    pub fn minimize(&self, w: u32) -> Res<()> {
        self.ask(w, "WM_CHANGE_STATE", [3, 0, 0, 0, 0])
    }
    pub fn close(&self, w: u32) -> Res<()> {
        self.ask(w, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0])
    }
    pub fn desktop(&self) -> Res<()> {
        let on = self.nums(self.root, "_NET_SHOWING_DESKTOP").first() == Some(&1);
        self.ask(self.root, "_NET_SHOWING_DESKTOP", [!on as u32, 0, 0, 0, 0])
    }
    pub fn focus(&self, w: u32) -> Res<()> {
        if self.active() == w {
            return Ok(());
        }
        self.ask(w, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0])?; // 2 — просит не само окно, а помощник: иначе система лишь мигнёт значком
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(25));
            if self.active() == w {
                std::thread::sleep(Duration::from_millis(40));
                return Ok(());
            }
        }
        Err("Система не дала переключиться на это окно. Щёлкните по нему и повторите.".into())
    }

    /// Содержимое окна на экране: слева, сверху, ширина, высота.
    pub fn inner(&self, w: u32) -> Option<[i32; 4]> {
        let g = self.c.get_geometry(w).ok()?.reply().ok()?;
        let p = self.c.translate_coordinates(w, self.root, 0, 0).ok()?.reply().ok()?;
        Some([p.dst_x as i32, p.dst_y as i32, g.width as i32, g.height as i32])
    }
    /// Рамка, которую рисует система, и тень, которую рисует само окно: слева, справа, сверху, снизу.
    fn edges(&self, w: u32, name: &str) -> [i32; 4] {
        <[u32; 4]>::try_from(self.nums(w, name)).map_or([0; 4], |v| v.map(|n| n as i32))
    }
    /// Окно вместе с рамкой, без тени.
    pub fn frame(&self, w: u32) -> Option<[i32; 4]> {
        let ([x, y, a, b], f, s) = (self.inner(w)?, self.edges(w, "_NET_FRAME_EXTENTS"), self.edges(w, "_GTK_FRAME_EXTENTS"));
        Some([x - f[0] + s[0], y - f[2] + s[2], a + f[0] + f[1] - s[0] - s[1], b + f[2] + f[3] - s[2] - s[3]])
    }
    pub fn set_frame(&self, w: u32, [x, y, a, b]: [i32; 4]) -> Res<()> {
        self.maximize(w, false)?;
        std::thread::sleep(Duration::from_millis(120)); // развёрнутое окно места не слушается
        let (f, s) = (self.edges(w, "_NET_FRAME_EXTENTS"), self.edges(w, "_GTK_FRAME_EXTENTS"));
        let (width, height) = ((a - f[0] - f[1] + s[0] + s[1]).max(1), (b - f[2] - f[3] + s[2] + s[3]).max(1));
        // Место — у рамки, размер — у содержимого: так их понимает диспетчер окон.
        let to = ConfigureWindowAux::new().x(x - s[0]).y(y - s[2]).width(width as u32).height(height as u32);
        self.c.configure_window(w, &to).map_err(bad)?.check().map_err(|_| "Это окно не двигается.".into())
    }
    /// Монитор этого окна без панелей.
    pub fn area(&self, w: u32) -> [i32; 4] {
        let f = self.frame(w).unwrap_or_default();
        let (cx, cy) = (f[0] + f[2] / 2, f[1] + f[3] / 2);
        let all: Vec<[i32; 4]> = self.c.randr_get_monitors(self.root, true).ok().and_then(|c| c.reply().ok()).map(|r| r.monitors.iter().map(|m| [m.x as i32, m.y as i32, m.width as i32, m.height as i32]).collect()).unwrap_or_default();
        let m = all.iter().find(|m| cx >= m[0] && cy >= m[1] && cx < m[0] + m[2] && cy < m[1] + m[3]).or(all.first()).copied().unwrap_or([0, 0, 1280, 720]);
        let Some(a) = self.nums(self.root, "_NET_WORKAREA").get(..4).map(|v| [v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32]) else { return m };
        let (x, y) = (m[0].max(a[0]), m[1].max(a[1]));
        [x, y, (m[0] + m[2]).min(a[0] + a[2]) - x, (m[1] + m[3]).min(a[1] + a[3]) - y]
    }

    /// Без композитора прозрачных окон не бывает: вокруг кружка был бы чёрный квадрат. Срезаем углы, как в Windows.
    pub fn round(&self, w: u32, side: u16) -> Res<()> {
        if self.c.get_selection_owner(self.atom("_NET_WM_CM_S0")).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.owner != 0) {
            return Ok(());
        }
        let r = side as f64 / 2.0;
        let rows: Vec<Rectangle> = (0..side).map(|y| {
            let half = (r * r - (y as f64 + 0.5 - r).powi(2)).max(0.0).sqrt();
            Rectangle { x: (r - half) as i16, y: y as i16, width: (half * 2.0) as u16, height: 1 }
        }).collect();
        self.c.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::YX_BANDED, w, 0, 0, &rows).map_err(bad)?.check().map_err(bad)
    }

    // -- снимок ------------------------------------------------------------------------------------

    /// Кусок экрана; None — весь.
    pub fn shot(&self, at: Option<[i32; 4]>) -> Res<Shot> {
        let e = "Снимок окна не получился.";
        let g = self.c.get_geometry(self.root).ok().and_then(|c| c.reply().ok()).ok_or(e)?;
        let [x, y, w, h] = at.unwrap_or([0, 0, g.width as i32, g.height as i32]);
        let (x0, y0) = (x.max(0), y.max(0));
        let (w, h) = ((x + w).min(g.width as i32) - x0, (y + h).min(g.height as i32) - y0);
        if w <= 0 || h <= 0 {
            return Err(e.into());
        }
        let i = self.c.get_image(ImageFormat::Z_PIXMAP, self.root, x0 as i16, y0 as i16, w as u16, h as u16, !0).ok().and_then(|c| c.reply().ok()).ok_or(e)?;
        if i.data.len() != (w * h * 4) as usize {
            return Err(e.into()); // экраны не на 24 бита давно не встречаются
        }
        Ok(Shot { width: w as u32, height: h as u32, rgb: i.data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect() })
    }

    // -- мышь ----------------------------------------------------------------------------------------

    pub fn cursor(&self) -> (i32, i32) {
        self.c.query_pointer(self.root).ok().and_then(|c| c.reply().ok()).map_or((0, 0), |p| (p.root_x as i32, p.root_y as i32))
    }
    fn fake(&self, kind: u8, detail: u8, x: i32, y: i32) -> Res<()> {
        self.c.xtest_fake_input(kind, detail, 0, self.root, x as i16, y as i16, 0).map_err(bad)?.check().map_err(bad)
    }
    pub fn motion(&self, x: i32, y: i32) -> Res<()> {
        self.fake(MOTION_NOTIFY_EVENT, 0, x, y)
    }
    /// Кнопки: 1 — левая, 3 — правая, 4 и 5 — колесо.
    pub fn button(&self, n: u8) -> Res<()> {
        self.fake(BUTTON_PRESS_EVENT, n, 0, 0)?;
        std::thread::sleep(Duration::from_millis(12));
        self.fake(BUTTON_RELEASE_EVENT, n, 0, 0)
    }

    // -- клавиатура ------------------------------------------------------------------------------------

    /// Раскладка: первая клавиша, знаков на клавишу, все знаки подряд.
    fn map(&self) -> Res<(u8, usize, Vec<u32>)> {
        let (a, b) = (self.c.setup().min_keycode, self.c.setup().max_keycode);
        let r = self.c.get_keyboard_mapping(a, b - a + 1).map_err(bad)?.reply().map_err(bad)?;
        Ok((a, r.keysyms_per_keycode as usize, r.keysyms))
    }
    fn code(&self, sym: u32) -> Res<Option<u8>> {
        let (a, n, all) = self.map()?;
        // Сначала там, где знак набирается без Shift.
        Ok((0..n).find_map(|col| all.chunks(n).position(|k| k[col] == sym)).map(|i| a + i as u8))
    }
    fn key(&self, code: u8, down: bool) -> Res<()> {
        self.fake(if down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT }, code, 0, 0)
    }
    /// Дать свободным клавишам нужные знаки, поработать ими и убрать их обратно. Так печатается любой язык при любой раскладке.
    fn lend<T>(&self, syms: &[u32], f: impl FnOnce(&HashMap<u32, u8>) -> Res<T>) -> Res<T> {
        let (a, n, all) = self.map()?;
        let free: Vec<u8> = all.chunks(n).enumerate().filter(|(_, k)| k.iter().all(|s| *s == 0)).map(|(i, _)| a + i as u8).collect();
        if free.len() < syms.len() {
            return Err("На клавиатуре нет свободной клавиши для этого знака.".into());
        }
        let used: HashMap<u32, u8> = syms.iter().copied().zip(free).collect();
        for (s, code) in &used {
            self.c.change_keyboard_mapping(1, *code, 2, &[*s, *s]).map_err(bad)?;
        }
        self.c.get_input_focus().map_err(bad)?.reply().map_err(bad)?; // дождаться, пока сервер всё применит
        std::thread::sleep(Duration::from_millis(80)); // программы перечитывают раскладку не сразу
        let r = f(&used);
        std::thread::sleep(Duration::from_millis(80));
        for code in used.values() {
            let _ = self.c.change_keyboard_mapping(1, *code, 2, &[0, 0]);
        }
        let _ = self.c.flush();
        r
    }
    /// Сочетание клавиш: ctrl+shift+t.
    pub fn chord(&self, keys: &str) -> Res<()> {
        let _one = self.input.lock().unwrap();
        let syms = keys.split('+').map(|k| sym(k).ok_or_else(|| format!("Не знаю клавишу «{k}»."))).collect::<Res<Vec<u32>>>()?;
        let mut codes = vec![];
        for s in &syms {
            codes.push(self.code(*s)?);
        }
        let press = |codes: &[u8]| -> Res<()> {
            let r = codes.iter().try_for_each(|c| self.key(*c, true));
            std::thread::sleep(Duration::from_millis(12));
            // Отпускаем в любом случае: зажатый Ctrl испортил бы человеку всю работу.
            codes.iter().rev().fold(r, |r, c| r.and(self.key(*c, false)))
        };
        if let Some(all) = codes.iter().copied().collect::<Option<Vec<u8>>>() {
            return press(&all);
        }
        let lost: Vec<u32> = syms.iter().zip(&codes).filter(|(_, c)| c.is_none()).map(|(s, _)| *s).collect();
        self.lend(&lost, |m| press(&syms.iter().zip(&codes).map(|(s, c)| c.unwrap_or_else(|| m[s])).collect::<Vec<_>>()))
    }
    /// Печать. go спрашивают перед каждым знаком: ошибка останавливает.
    pub fn print(&self, text: &str, go: &dyn Fn() -> Res<()>) -> Res<()> {
        let _one = self.input.lock().unwrap();
        // Caps Lock превратил бы всё в заглавные.
        let caps = self.c.query_pointer(self.root).ok().and_then(|c| c.reply().ok()).is_some_and(|p| p.mask.contains(KeyButMask::LOCK));
        let toggle = |on: bool| if on { if let Ok(Some(c)) = self.code(0xffe5) { let _ = self.key(c, true).and_then(|_| self.key(c, false)); } };
        toggle(caps);
        let all: Vec<u32> = text.chars().map(letter).collect();
        let mut r = Ok(());
        // Свободных клавиш обычно несколько десятков: берём текст кусками, в каждом не больше восьми разных знаков.
        let mut at = 0;
        while at < all.len() && r.is_ok() {
            let (mut set, mut end) = (vec![], at);
            while end < all.len() && (set.contains(&all[end]) || set.len() < 8) {
                if !set.contains(&all[end]) { set.push(all[end]) }
                end += 1;
            }
            r = self.lend(&set, |m| all[at..end].iter().try_for_each(|s| {
                go()?;
                self.key(m[s], true)?;
                self.key(m[s], false)?;
                std::thread::sleep(Duration::from_millis(10));
                Ok(())
            }));
            at = end;
        }
        toggle(caps);
        r
    }
    /// Нажать Esc и подержать, как это делает человек. Только для проверки.
    pub fn hold_escape(&self) -> Res<()> {
        let c = self.code(0xff1b)?.ok_or("нет клавиши Esc")?;
        self.key(c, true)?;
        std::thread::sleep(Duration::from_millis(70));
        self.key(c, false)
    }
    /// Нажат ли сейчас Esc.
    pub fn escape(&self) -> bool {
        static CODE: OnceLock<u8> = OnceLock::new();
        let c = *CODE.get_or_init(|| self.code(0xff1b).ok().flatten().unwrap_or(9));
        self.c.query_keymap().ok().and_then(|q| q.reply().ok()).is_some_and(|k| k.keys[c as usize / 8] & (1 << (c % 8)) != 0)
    }
}

/// Знак -> его номер в X11. Перевод строки и табуляция — клавиши.
fn letter(c: char) -> u32 {
    match c {
        '\n' => 0xff0d,
        '\t' => 0xff09,
        c if (0x20..0x7f).contains(&(c as u32)) || (0xa0..0x100).contains(&(c as u32)) => c as u32,
        c => 0x0100_0000 | c as u32,
    }
}
fn sym(k: &str) -> Option<u32> {
    Some(match k {
        "ctrl" => 0xffe3, "shift" => 0xffe1, "alt" => 0xffe9, "win" => 0xffeb, "enter" => 0xff0d, "esc" => 0xff1b, "tab" => 0xff09, "space" => 0x20,
        "backspace" => 0xff08, "delete" => 0xffff, "insert" => 0xff63, "up" => 0xff52, "down" => 0xff54, "left" => 0xff51, "right" => 0xff53, "pageup" => 0xff55,
        "pagedown" => 0xff56, "home" => 0xff50, "end" => 0xff57, "printscreen" => 0xff61, "plus" => 0x2b, "minus" => 0x2d,
        _ => {
            if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) {
                return Some(0xffbd + n);
            }
            let mut c = k.chars();
            return match (c.next(), c.next()) {
                (Some(x), None) if x.is_ascii_graphic() => Some(x as u32),
                _ => None,
            };
        }
    })
}

/// Считать щелчки во всей системе. Своя связь: ожидание событий занимает поток целиком.
pub fn on_click(f: impl Fn() + Send + 'static) {
    if wayland() {
        return;
    }
    let run = move || -> Result<(), Box<dyn std::error::Error>> {
        let (c, n) = x11rb::connect(None)?;
        c.xinput_xi_query_version(2, 2)?.reply()?;
        let mask = xinput::EventMask { deviceid: 1, mask: vec![xinput::XIEventMask::RAW_BUTTON_PRESS] }; // 1 — все главные устройства
        c.xinput_xi_select_events(c.setup().roots[n].root, &[mask])?.check()?;
        loop {
            if let Event::XinputRawButtonPress(e) = c.wait_for_event()? {
                if e.detail <= 3 {
                    f(); // 4 и дальше — колесо
                }
            }
        }
    };
    let _ = std::thread::Builder::new().name("clicks".into()).spawn(move || if let Err(e) = run() { log::warn!("щелчки не видны: {e}") });
}
