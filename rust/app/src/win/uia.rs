//! Все обращения к UI Automation — из одного потока (так советует Microsoft) и с пределом времени.

use kira_core::screen::Element;
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, VARIANT_FALSE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

const SILENT: &str = "окно не отвечает";
type Items = (Vec<Element>, Vec<String>);
type Job = Box<dyn FnOnce(&IUIAutomation) + Send>;

pub struct Uia(Mutex<Sender<Job>>);

const CLICKABLE: [&str; 13] = ["Button", "Hyperlink", "MenuItem", "TabItem", "ListItem", "CheckBox", "RadioButton", "TreeItem", "SplitButton", "Edit", "ComboBox", "Document", "DataItem"];

fn kind(t: UIA_CONTROLTYPE_ID) -> &'static str {
    match t.0 {
        50000 => "Button", 50001 => "Calendar", 50002 => "CheckBox", 50003 => "ComboBox", 50004 => "Edit", 50005 => "Hyperlink", 50006 => "Image", 50007 => "ListItem", 50008 => "List", 50009 => "Menu",
        50010 => "MenuBar", 50011 => "MenuItem", 50012 => "ProgressBar", 50013 => "RadioButton", 50014 => "ScrollBar", 50015 => "Slider", 50016 => "Spinner", 50017 => "StatusBar", 50018 => "Tab",
        50019 => "TabItem", 50020 => "Text", 50021 => "ToolBar", 50022 => "ToolTip", 50023 => "Tree", 50024 => "TreeItem", 50025 => "Custom", 50026 => "Group", 50027 => "Thumb", 50028 => "DataGrid",
        50029 => "DataItem", 50030 => "Document", 50031 => "SplitButton", 50032 => "Window", 50033 => "Pane", 50034 => "Header", 50035 => "HeaderItem", 50036 => "Table", 50037 => "TitleBar",
        50038 => "Separator", _ => "",
    }
}

fn worker() -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    std::thread::Builder::new().name("uia".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let a: IUIAutomation = match CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
            Ok(a) => a,
            Err(e) => return log::error!("чтение окон не запустилось: {e}"),
        };
        while let Ok(job) = rx.recv() {
            job(&a);
        }
    }).expect("поток");
    tx
}

impl Uia {
    pub fn new() -> Self {
        Uia(Mutex::new(worker()))
    }
    fn ask<T: Send + 'static>(&self, limit: Duration, f: impl FnOnce(&IUIAutomation) -> windows::core::Result<T> + Send + 'static) -> Result<T, String> {
        let (tx, rx) = channel();
        let sent = self.0.lock().unwrap().send(Box::new(move |a| drop(tx.send(f(a)))));
        match (sent, rx.recv_timeout(limit)) {
            (Ok(()), Ok(r)) => r.map_err(|e| e.to_string()),
            _ => {
                *self.0.lock().unwrap() = worker(); // поток застрял в зависшей программе: заводим новый
                Err(SILENT.into())
            }
        }
    }
    pub fn read(&self, window: isize, browser: bool) -> Result<Items, String> {
        self.ask(Duration::from_secs(8), move |a| unsafe { read(a, window, browser) })
    }
    /// Щёлкнуть переключатель по имени, без мыши. Нажали, а ответа нет — значит, Windows спрашивает человека.
    pub fn toggle(&self, window: isize, name: &str) -> Result<(), String> {
        const WAIT: u8 = 0;
        const PRESSED: u8 = 1;
        const LATE: u8 = 2;
        let name = name.to_string();
        let step = Arc::new(AtomicU8::new(WAIT));
        let s = step.clone();
        let r = self.ask(Duration::from_secs(8), move |a| unsafe {
            let named = a.CreatePropertyCondition(UIA_NamePropertyId, &windows::core::VARIANT::from(name.as_str()))?;
            let can = a.CreatePropertyCondition(UIA_IsTogglePatternAvailablePropertyId, &windows::core::VARIANT::from(true))?;
            let e = a.ElementFromHandle(HWND(window as *mut _))?.FindFirst(TreeScope_Subtree, &a.CreateAndCondition(&named, &can)?)?;
            let p = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?;
            // Нашли слишком поздно — не трогаем: нажмёт мышь, и вышло бы два раза.
            if s.compare_exchange(WAIT, PRESSED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                return Ok(());
            }
            p.Toggle()
        });
        match r {
            Err(e) if e == SILENT && step.compare_exchange(WAIT, LATE, Ordering::SeqCst, Ordering::SeqCst) == Err(PRESSED) => Ok(()),
            r => r,
        }
    }
    /// Выделенный текст поля в фокусе и можно ли его заменить. None — программа об этом не сообщает.
    pub fn selected(&self) -> Result<(String, Option<bool>), String> {
        self.ask(Duration::from_secs(3), |a| unsafe {
            let e = a.GetFocusedElement()?;
            let k = kind(e.CurrentControlType()?);
            let fixed = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok().and_then(|v| v.CurrentIsReadOnly().ok()).map(|b| b.as_bool());
            // Word, Блокнот — это «документ» без признака «только чтение»; страница браузера и PDF его имеют.
            let editable = match (k, fixed) {
                (_, Some(f)) => Some(!f),
                ("Edit" | "Document", None) => Some(true),
                _ => None,
            };
            let mut text = String::new();
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                if let Ok(all) = p.GetSelection() {
                    for i in 0..all.Length().unwrap_or(0) {
                        text += &all.GetElement(i)?.GetText(200_000)?.to_string();
                    }
                }
            }
            Ok((text, editable))
        })
    }
    /// Имя, вид и признак пароля у элемента в фокусе.
    pub fn focused(&self) -> Result<(String, String, bool), String> {
        self.ask(Duration::from_secs(3), |a| unsafe {
            let Ok(e) = a.GetFocusedElement() else { return Ok(Default::default()) };
            let name = e.CurrentName().map(|n| n.to_string()).unwrap_or_default();
            Ok((name.trim().to_string(), kind(e.CurrentControlType()?).to_string(), e.CurrentIsPassword().map(|p| p.as_bool()).unwrap_or(false)))
        })
    }
}

/// Включён ли переключатель; None — это не переключатель.
unsafe fn toggled(e: &IUIAutomationElement) -> Option<bool> {
    let can = e.GetCachedPropertyValue(UIA_IsTogglePatternAvailablePropertyId).ok().and_then(|v| bool::try_from(&v).ok())?;
    let state = e.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId).ok().and_then(|v| i32::try_from(&v).ok())?;
    if !can { return None; }
    match state { 0 => Some(false), 1 => Some(true), _ => None }
}

unsafe fn read(a: &IUIAutomation, window: isize, browser: bool) -> windows::core::Result<Items> {
    let root = a.ElementFromHandle(HWND(window as *mut _))?;
    let req = a.CreateCacheRequest()?;
    for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsPasswordPropertyId, UIA_IsTogglePatternAvailablePropertyId, UIA_ToggleToggleStatePropertyId] {
        req.AddProperty(p)?;
    }
    req.SetTreeScope(TreeScope_Subtree)?;
    let seen = a.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &windows::core::VARIANT::from(false))?;
    let _ = VARIANT_FALSE;
    req.SetTreeFilter(&a.CreateAndCondition(&a.RawViewCondition()?, &seen)?)?;
    let bounds = root.CurrentBoundingRectangle()?;
    let (mut page, mut rest, mut texts): (Vec<Element>, Vec<Element>, Vec<String>) = (vec![], vec![], vec![]);
    let mut stack = vec![(root.BuildUpdatedCache(&req)?, false)];
    let end = Instant::now() + Duration::from_secs(4);
    while let Some((e, inside)) = stack.pop() {
        if page.len() + rest.len() >= 400 || Instant::now() > end {
            break;
        }
        let k = e.CachedControlType().map(kind).unwrap_or("");
        let r = e.CachedBoundingRectangle().unwrap_or_default();
        let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let shown = r.right > r.left && r.bottom > r.top && (bounds.left..=bounds.right).contains(&x) && (bounds.top..=bounds.bottom).contains(&y);
        let inside = inside || (browser && k == "Document" && shown);
        let name = e.CachedName().map(|n| n.to_string()).unwrap_or_default().trim().to_string();
        if shown && !name.is_empty() {
            if CLICKABLE.contains(&k) && !(browser && k == "Document") {
                let into = if inside { &mut page } else { &mut rest };
                let el = Element { password: k == "Edit" && e.CachedIsPassword().is_ok_and(|p| p.as_bool()), kind: k.into(), x, y, name, on: toggled(&e) };
                match into.last_mut().filter(|l| l.name == el.name) {
                    Some(l) => *l = el, // пункт списка и ссылка в нём — одно и то же
                    None => into.push(el),
                }
            } else if k == "Text" && texts.len() < 25 && name.chars().count() <= 160 && name.chars().any(char::is_alphanumeric) && !texts.contains(&name) {
                texts.push(name);
            }
        }
        if let Ok(kids) = e.GetCachedChildren() {
            for i in (0..kids.Length().unwrap_or(0)).rev() {
                if let Ok(k) = kids.GetElement(i) {
                    stack.push((k, inside));
                }
            }
        }
    }
    page.extend(rest); // сначала содержимое страницы, потом панели браузера
    Ok((page, texts))
}
