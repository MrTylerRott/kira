//! Чтение окон через AT-SPI — то же, чем пользуются программы для незрячих. Работает и в X11, и в Wayland.
//!
//! Каждый вопрос идёт к самой программе через D-Bus, поэтому об элементах спрашиваем сразу пачками, а не по одному.

use futures_util::future::{join_all, select, Either};
use kira_core::screen::Element;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type};
use zbus::Connection;

const A: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";

/// Элемент окна: программа на шине и место в ней.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Node(pub String, pub OwnedObjectPath);

static BUS: Mutex<(Option<Connection>, Option<Instant>)> = Mutex::new((None, None));

/// Связь, которая уже есть.
fn bus() -> Option<Connection> {
    BUS.lock().unwrap().0.clone()
}
/// Связаться; не вышло — чаще раза в десять секунд не пробуем.
pub fn works() -> bool {
    let mut b = BUS.lock().unwrap();
    if b.0.is_some() || b.1.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
        return b.0.is_some();
    }
    b.1 = Some(Instant::now());
    let go = async {
        let s = Connection::session().await?;
        // Браузеры и программы на Qt рассказывают о себе, только когда знают, что их читают.
        if let Err(e) = s.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.freedesktop.DBus.Properties"), "Set", &("org.a11y.Status", "IsEnabled", zbus::zvariant::Value::from(true))).await {
            log::info!("чтение окон: {e}");
        }
        let at: String = s.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).await?.body().deserialize()?;
        zbus::connection::Builder::address(at.as_str())?.method_timeout(Duration::from_millis(1500)).build().await
    };
    b.0 = zbus::block_on(async {
        match select(pin!(go), pin!(async_io::Timer::after(Duration::from_secs(5)))).await {
            Either::Left((r, _)) => r.inspect_err(|e| log::warn!("окна не читаются: {e}")).ok(),
            Either::Right(_) => None,
        }
    });
    b.0.is_some()
}
/// Обращение к окнам с общим пределом времени: ни зависшая программа, ни сама шина Киру не держат. Не уложились — связь начинаем заново.
fn within<T>(seconds: u64, f: impl Future<Output = T>) -> Option<T> {
    if !works() {
        return None;
    }
    zbus::block_on(async {
        match select(pin!(f), pin!(async_io::Timer::after(Duration::from_secs(seconds)))).await {
            Either::Left((v, _)) => Some(v),
            Either::Right(_) => {
                log::warn!("чтение окон: нет ответа за {seconds} с, подключаюсь заново");
                *BUS.lock().unwrap() = (None, None);
                None
            }
        }
    })
}

async fn ask<R: DeserializeOwned + Type>(n: &Node, face: &str, what: &str, body: &(impl Serialize + zbus::zvariant::DynamicType)) -> Option<R> {
    bus()?.call_method(Some(n.0.as_str()), &n.1, Some(face), what, body).await.ok()?.body().deserialize().ok()
}
async fn prop<T: TryFrom<OwnedValue>>(n: &Node, face: &str, what: &str) -> Option<T> {
    let v: OwnedValue = ask(n, "org.freedesktop.DBus.Properties", "Get", &(face, what)).await?;
    T::try_from(v).ok()
}
async fn kids(n: &Node) -> Vec<Node> {
    ask::<Vec<(String, OwnedObjectPath)>>(n, A, "GetChildren", &()).await.unwrap_or_default().into_iter().map(|(b, p)| Node(b, p)).collect()
}
/// Страница внутри программы на WebKit живёт в другом процессе и подключена через «сокет»: в общем списке его детей нет,
/// но поштучно они отдаются.
async fn plugged(n: &Node) -> Vec<Node> {
    if prop::<i32>(n, A, "ChildCount").await.unwrap_or(0) < 1 {
        return vec![];
    }
    ask::<(String, OwnedObjectPath)>(n, A, "GetChildAtIndex", &(0i32,)).await.map(|(b, p)| Node(b, p)).filter(|k| !k.1.as_str().ends_with("/null")).into_iter().collect()
}
async fn states(n: &Node) -> u64 {
    ask::<Vec<u32>>(n, A, "GetState", &()).await.map_or(0, |v| v.iter().enumerate().take(2).fold(0, |a, (i, x)| a | (*x as u64) << (32 * i)))
}
async fn words(n: &Node, most: i32) -> String {
    let t: String = ask(n, TEXT, "GetText", &(0i32, most)).await.unwrap_or_default();
    t.replace('\u{fffc}', " ").trim().into() // этот знак стоит на месте вложенных картинок и ссылок
}
/// Слева, сверху, ширина, высота — от угла окна.
async fn place(n: &Node) -> [i32; 4] {
    ask::<(i32, i32, i32, i32)>(n, "org.a11y.atspi.Component", "GetExtents", &(1u32,)).await.map_or([0; 4], |(a, b, c, d)| [a, b, c, d])
}

const ACTIVE: u64 = 1 << 1;
const EDITABLE: u64 = 1 << 7;
const FOCUSED: u64 = 1 << 12;
const SHOWING: u64 = 1 << 25;

/// Вид элемента теми же словами, что в Windows: по ним работают защита и подсказки модели. Номера ролей — из atspi-constants.h.
fn kind(role: u32, st: u64) -> &'static str {
    match role {
        43 | 62 => "Button",
        88 => "Hyperlink",
        35 | 33 | 59 => "MenuItem",
        8 | 45 => "MenuItem",
        37 => "TabItem",
        32 | 56 | 90 | 26 => "ListItem",
        91 => "TreeItem",
        7 => "CheckBox",
        44 => "RadioButton",
        11 => "ComboBox",
        40 | 79 | 52 | 76 | 77 => "Edit",
        60 => "Document",
        61 | 73 | 85 | 94 if st & EDITABLE != 0 => "Edit",
        61 | 29 | 116 | 73 | 81 | 54 => "Text",
        83 => "Heading",
        82 | 92..=96 => "Document",
        27 => "Image",
        23 | 69 | 16 | 2 => "Window",
        31 | 98 | 55 | 65 | 66 => "List",
        49 | 68 | 39 | 20 => "Pane",
        85 | 99 => "Group",
        0 | 67 => "Unknown",
        _ => "Custom",
    }
}
/// Просто коробка для других элементов. WebKit и некоторые программы забывают пометить её видимой.
fn wrap(role: u32) -> bool {
    matches!(role, 0 | 20 | 39 | 49 | 67 | 68 | 86)
}
const CLICKABLE: [&str; 12] = ["Button", "Hyperlink", "MenuItem", "TabItem", "ListItem", "TreeItem", "CheckBox", "RadioButton", "Edit", "ComboBox", "Document", "Image"];

struct Info {
    node: Node,
    role: u32,
    st: u64,
    name: String,
    /// у надписей — сам текст
    said: String,
    at: [i32; 4],
    kids: Vec<Node>,
}

async fn info(node: Node) -> Info {
    let (role, st) = futures_util::join!(async { ask::<u32>(&node, A, "GetRole", &()).await.unwrap_or(0) }, states(&node));
    let mut i = Info { node, role, st, name: String::new(), said: String::new(), at: [0; 4], kids: vec![] };
    // Невидимую ветку дальше не читаем: в меню и списках таких тысячи.
    if st & SHOWING == 0 && !wrap(role) {
        return i;
    }
    let n = &i.node;
    // 67, 72, 82 и 84 — то же самое у WebKit, см. shift.
    let text = matches!(role, 29 | 61 | 67 | 72 | 73 | 81..=85 | 116) && st & EDITABLE == 0;
    let (name, at, kids, said) = futures_util::join!(async { prop::<String>(n, A, "Name").await.unwrap_or_default() }, place(n), kids(n), async { if text { words(n, 200).await } else { String::new() } });
    let kids = if kids.is_empty() && role == 20 { plugged(n).await } else { kids };
    (i.name, i.at, i.kids, i.said) = (name.trim().into(), at, kids, said.split_whitespace().collect::<Vec<_>>().join(" "));
    if i.name.is_empty() && (role == 78 || kind(role, st) == "Edit") {
        i.name = label(&i.node).await;
    }
    i
}
/// Как называется поле: по надписи рядом или по подсказке внутри.
async fn label(n: &Node) -> String {
    for (what, to) in ask::<Vec<(u32, Vec<(String, OwnedObjectPath)>)>>(n, A, "GetRelationSet", &()).await.unwrap_or_default() {
        // 2 — «подписан элементом»
        if let (2, Some((b, p))) = (what, to.into_iter().next()) {
            let l = Node(b, p);
            let t = prop::<String>(&l, A, "Name").await.unwrap_or_default();
            if !t.trim().is_empty() {
                return t.trim().trim_end_matches(':').into();
            }
        }
    }
    let all: HashMap<String, String> = ask(n, A, "GetAttributes", &()).await.unwrap_or_default();
    let hint = all.get("placeholder-text").or(all.get("placeholder")).cloned().unwrap_or_default();
    if hint.is_empty() { prop::<String>(n, A, "Description").await.unwrap_or_default().trim().into() } else { hint }
}

/// Прочитанное окно.
#[derive(Default)]
pub struct Page {
    /// элемент, его место от угла окна и он сам в дереве
    pub items: Vec<(Element, Node)>,
    pub texts: Vec<String>,
    pub focus: Option<Focus>,
    /// размер окна по словам программы
    pub size: (i32, i32),
}
#[derive(Clone, Debug)]
pub struct Focus {
    pub node: Node,
    pub name: String,
    pub kind: &'static str,
    pub password: bool,
    pub terminal: bool,
    pub editable: bool,
}

/// Элементы и видимый текст окна; порядок — как в дереве, содержимое страницы раньше панелей браузера.
pub fn read(window: &Node, browser: bool) -> Page {
    let end = Instant::now() + Duration::from_secs(4);
    let mut all: HashMap<Node, Info> = HashMap::new();
    let mut web: HashSet<Node> = HashSet::new();
    within(8, async {
        let mut next = vec![window.clone()];
        while !next.is_empty() && all.len() < 4000 && Instant::now() < end {
            let mut more = vec![];
            for part in next.chunks(64) {
                if Instant::now() > end {
                    break;
                }
                for i in join_all(part.iter().cloned().map(info)).await {
                    if web.contains(&i.node) || i.node.0.starts_with("org.webkit") || i.node.1.contains("/webkit/") {
                        web.extend(i.kids.iter().cloned().chain([i.node.clone()]));
                    }
                    more.extend(i.kids.iter().take(500).filter(|k| !all.contains_key(k)).cloned());
                    all.insert(i.node.clone(), i);
                }
            }
            next = more;
        }
    });
    // WebKit 2.50 называет роли после 67-й на единицу меньшими номерами: сама страница у него 94 вместо 95. Проверено на
    // Ubuntu 22.04. Исправят — страница станет 95, и поправка выключится сама.
    if web.iter().any(|n| all.get(n).is_some_and(|i| i.role == 94)) && !web.iter().any(|n| all.get(n).is_some_and(|i| i.role == 95)) {
        for n in &web {
            if let Some(i) = all.get_mut(n).filter(|i| i.role > 67) { i.role += 1 }
        }
    }
    let mut out = Page::default();
    let Some(top) = all.get(window) else { return out };
    out.size = (top.at[2], top.at[3]);
    let (mut page, mut rest): (Vec<(Element, Node)>, Vec<(Element, Node)>) = (vec![], vec![]);
    let mut stack = vec![(window.clone(), false)];
    let mut seen = HashSet::new();
    while let Some((n, inside)) = stack.pop() {
        let Some(i) = all.get(&n).filter(|_| seen.insert(n.clone())) else { continue };
        let k = kind(i.role, i.st);
        if i.st & FOCUSED != 0 && k != "Window" {
            out.focus = Some(Focus { node: n.clone(), name: i.name.clone(), kind: k, password: i.role == 40, terminal: i.role == 60, editable: i.st & EDITABLE != 0 });
        }
        let (x, y) = (i.at[0] + i.at[2] / 2, i.at[1] + i.at[3] / 2);
        let shown = i.st & SHOWING != 0 && i.at[2] > 0 && i.at[3] > 0 && (out.size.0 <= 0 || (x >= 0 && y >= 0 && x <= out.size.0 && y <= out.size.1));
        let inside = inside || (browser && k == "Document" && shown);
        if shown && ["Text", "Heading", "Group"].contains(&k) {
            let t = if i.said.is_empty() { &i.name } else { &i.said };
            if out.texts.len() < 25 && (1..=160).contains(&t.chars().count()) && t.chars().any(char::is_alphanumeric) && !out.texts.contains(t) {
                out.texts.push(t.clone());
            }
        } else if shown && CLICKABLE.contains(&k) && !(browser && k == "Document") && page.len() + rest.len() < 400 {
            let mut name = i.name.clone();
            if name.is_empty() && k != "Edit" {
                name = inner(&all, i, 3); // у строк списков и кнопок со значком имя лежит внутри
            }
            if name.is_empty() && k == "Edit" {
                name = "поле ввода".into();
            }
            if !name.is_empty() {
                let el = (Element { name, kind: k.into(), x, y, password: i.role == 40, ..Default::default() }, n.clone());
                let into = if inside { &mut page } else { &mut rest };
                match into.last_mut().filter(|l| l.0.name == el.0.name) {
                    Some(l) => *l = el, // строка и ссылка в ней — одно и то же
                    None => into.push(el),
                }
            }
        }
        stack.extend(i.kids.iter().rev().map(|c| (c.clone(), inside)));
    }
    page.extend(rest);
    out.items = page;
    out
}
fn inner(all: &HashMap<Node, Info>, i: &Info, deep: usize) -> String {
    for c in i.kids.iter().take(8).filter_map(|k| all.get(k)) {
        let t = if c.said.is_empty() { c.name.clone() } else { c.said.clone() };
        let t = if t.is_empty() && deep > 0 { inner(all, c, deep - 1) } else { t };
        if !t.is_empty() {
            return t;
        }
    }
    String::new()
}

// -- окна --------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Win {
    pub node: Node,
    pub pid: u32,
    pub app: String,
    pub title: String,
    pub active: bool,
}

/// Окна всех программ, которые о себе рассказывают.
pub fn windows() -> Vec<Win> {
    let Ok(at) = OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root") else { return vec![] };
    let root = Node("org.a11y.atspi.Registry".into(), at);
    let all = within(5, async {
        let Some(b) = &bus() else { return vec![] };
        let apps = kids(&root).await;
        let each = apps.iter().map(|a| async move {
            let pid = async { b.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &(a.0.as_str(),)).await.ok()?.body().deserialize::<u32>().ok() };
            let (pid, app, wins) = futures_util::join!(pid, async { prop::<String>(a, A, "Name").await.unwrap_or_default() }, kids(a));
            let app = app.to_lowercase();
            // Сама оболочка рабочего стола — тоже программа, но не та, с которой человек работает.
            if ["gnome-shell", "mutter-x11-frames", "plasmashell", "kwin_wayland"].contains(&app.as_str()) {
                return vec![];
            }
            join_all(wins.into_iter().map(|n| async { let (st, title) = futures_util::join!(states(&n), async { prop::<String>(&n, A, "Name").await.unwrap_or_default() }); (n, st, title) })).await.into_iter()
                .filter(|(_, st, _)| st & SHOWING != 0).map(|(node, st, title)| Win { node, pid: pid.unwrap_or(0), app: app.clone(), title, active: st & ACTIVE != 0 }).collect()
        });
        join_all(each).await.into_iter().flatten().collect()
    });
    all.unwrap_or_default()
}

// -- действия ------------------------------------------------------------------------------------------

/// Нажать без мыши. false — элемент так не умеет.
pub fn press(n: &Node) -> bool {
    const FACE: &str = "org.a11y.atspi.Action";
    within(5, async {
        // Весь список сразу отдаёт GetActions, но звать его нельзя: в Ubuntu 22.04 от него аварийно закрывается сама
        // программа, которую читают (ошибка at-spi2-atk). Спрашиваем имена по одному, как это делает libatspi.
        let mut all: Vec<String> = vec![];
        for i in 0..prop::<i32>(n, FACE, "NActions").await.unwrap_or(0).min(8) {
            all.push(ask::<String>(n, FACE, "GetName", &(i,)).await.unwrap_or_default().to_lowercase());
        }
        let known = ["click", "press", "activate", "jump", "toggle", "open", "select"];
        let at = known.iter().find_map(|k| all.iter().position(|a| a == k)).or((all.len() == 1).then_some(0));
        match at {
            Some(i) => ask::<bool>(n, FACE, "DoAction", &(i as i32,)).await == Some(true),
            None => false,
        }
    }) == Some(true)
}
pub fn grab(n: &Node) -> bool {
    within(3, ask::<bool>(n, "org.a11y.atspi.Component", "GrabFocus", &())) == Some(Some(true))
}
/// Выделенный в этом поле текст.
pub fn selected(n: &Node) -> String {
    within(3, async {
        let Some((a, b)) = ask::<(i32, i32)>(n, TEXT, "GetSelection", &(0i32,)).await.filter(|(a, b)| b > a) else { return String::new() };
        ask(n, TEXT, "GetText", &(a, b)).await.unwrap_or_default()
    }).unwrap_or_default()
}
/// Вписать текст на место курсора, вместо выделенного. Так можно печатать и в Wayland, но умеют это не все программы.
pub fn insert(n: &Node, text: &str) -> bool {
    const FACE: &str = "org.a11y.atspi.EditableText";
    within(5, async {
        let mut at: i32 = prop(n, TEXT, "CaretOffset").await.unwrap_or(-1);
        if let Some((a, b)) = ask::<(i32, i32)>(n, TEXT, "GetSelection", &(0i32,)).await.filter(|(a, b)| b > a) {
            if ask::<bool>(n, FACE, "DeleteText", &(a, b)).await == Some(true) {
                at = a;
            }
        }
        // Длину программы понимают по-разному, буквами или байтами: байтов не меньше, а лишнее отбрасывается.
        let ok = at >= 0 && ask::<bool>(n, FACE, "InsertText", &(at, text, text.len() as i32)).await == Some(true);
        if ok {
            let _: Option<bool> = ask(n, TEXT, "SetCaretOffset", &(at + text.chars().count() as i32,)).await;
        }
        ok
    }) == Some(true)
}
