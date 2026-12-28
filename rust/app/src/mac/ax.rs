//! Чтение окон через Универсальный доступ macOS. Все запросы — с пределом времени: зависшая программа не держит Киру.

use accessibility_sys::*;
use core_foundation::array::{CFArray, CFArrayGetTypeID, CFArrayRef};
use core_foundation::base::{CFEqual, CFGetTypeID, CFRelease, CFRetain, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringGetTypeID, CFStringRef};
use core_graphics::geometry::{CGPoint, CGSize};
use kira_core::screen::Element;
use std::ffi::c_void;
use std::time::{Duration, Instant};

extern "C" {
    /// Номер окна для списка окон системы. Закрытая функция, но другой связи между ними нет; ей пользуются все
    /// программы, раскладывающие окна.
    fn _AXUIElementGetWindow(e: AXUIElementRef, id: *mut u32) -> AXError;
}

/// Элемент окна; освобождается сам.
pub struct Ax(AXUIElementRef);
// Элементы Универсального доступа можно спрашивать из любого потока.
unsafe impl Send for Ax {}

impl Drop for Ax {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0 as CFTypeRef) }
    }
}
impl Clone for Ax {
    fn clone(&self) -> Self {
        unsafe { CFRetain(self.0 as CFTypeRef) };
        Ax(self.0)
    }
}
impl PartialEq for Ax {
    fn eq(&self, o: &Self) -> bool {
        unsafe { CFEqual(self.0 as CFTypeRef, o.0 as CFTypeRef) != 0 }
    }
}

/// Разрешил ли человек Универсальный доступ; ask — показать системное окно с просьбой.
pub fn trusted(ask: bool) -> bool {
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let o = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(ask).as_CFType())]);
        AXIsProcessTrustedWithOptions(o.as_concrete_TypeRef())
    }
}

impl Ax {
    pub fn app(pid: i32) -> Self {
        let a = unsafe { Ax(AXUIElementCreateApplication(pid)) };
        a.limit(1.5);
        a
    }
    pub fn system() -> Self {
        let a = unsafe { Ax(AXUIElementCreateSystemWide()) };
        a.limit(1.5);
        a
    }
    pub fn pid(&self) -> i32 {
        let mut p = 0;
        unsafe { AXUIElementGetPid(self.0, &mut p) };
        p
    }
    fn limit(&self, s: f32) {
        unsafe { AXUIElementSetMessagingTimeout(self.0, s) };
    }
    /// Значение, которым теперь владеем мы.
    fn raw(&self, name: &str) -> Option<CFTypeRef> {
        let (n, mut v): (_, CFTypeRef) = (CFString::new(name), std::ptr::null());
        let e = unsafe { AXUIElementCopyAttributeValue(self.0, n.as_concrete_TypeRef(), &mut v) };
        (e == kAXErrorSuccess && !v.is_null()).then_some(v)
    }
    pub fn text(&self, name: &str) -> String {
        let Some(v) = self.raw(name) else { return String::new() };
        unsafe {
            if CFGetTypeID(v) == CFStringGetTypeID() {
                return CFString::wrap_under_create_rule(v as CFStringRef).to_string();
            }
            CFRelease(v);
        }
        String::new()
    }
    pub fn flag(&self, name: &str) -> Option<bool> {
        let v = self.raw(name)?;
        unsafe {
            if CFGetTypeID(v) == CFBoolean::type_id() {
                return Some(CFBoolean::wrap_under_create_rule(v as _).into());
            }
            CFRelease(v);
        }
        None
    }
    pub fn child(&self, name: &str) -> Option<Ax> {
        let v = self.raw(name)?;
        unsafe {
            if CFGetTypeID(v) == AXUIElementGetTypeID() {
                return Some(Ax(v as AXUIElementRef));
            }
            CFRelease(v);
        }
        None
    }
    pub fn list(&self, name: &str) -> Vec<Ax> {
        let Some(v) = self.raw(name) else { return vec![] };
        unsafe {
            if CFGetTypeID(v) != CFArrayGetTypeID() {
                CFRelease(v);
                return vec![];
            }
            let a: CFArray<*const c_void> = CFArray::wrap_under_create_rule(v as CFArrayRef);
            a.iter().filter(|p| CFGetTypeID(**p as CFTypeRef) == AXUIElementGetTypeID()).map(|p| {
                CFRetain(*p as CFTypeRef);
                Ax(*p as AXUIElementRef)
            }).collect()
        }
    }
    fn point(&self, name: &str) -> Option<CGPoint> {
        let v = self.raw(name)?;
        let mut p = CGPoint::new(0.0, 0.0);
        let ok = unsafe { AXValueGetValue(v as AXValueRef, kAXValueTypeCGPoint, &mut p as *mut _ as *mut c_void) };
        unsafe { CFRelease(v) };
        ok.then_some(p)
    }
    fn size(&self, name: &str) -> Option<CGSize> {
        let v = self.raw(name)?;
        let mut p = CGSize::new(0.0, 0.0);
        let ok = unsafe { AXValueGetValue(v as AXValueRef, kAXValueTypeCGSize, &mut p as *mut _ as *mut c_void) };
        unsafe { CFRelease(v) };
        ok.then_some(p)
    }
    /// Слева, сверху, ширина, высота — в точках экрана, как и у мыши.
    pub fn frame(&self) -> Option<[i32; 4]> {
        let (p, s) = (self.point("AXPosition")?, self.size("AXSize")?);
        Some([p.x as i32, p.y as i32, s.width as i32, s.height as i32])
    }
    pub fn set_frame(&self, f: [i32; 4]) -> bool {
        let (p, s) = (CGPoint::new(f[0] as f64, f[1] as f64), CGSize::new(f[2] as f64, f[3] as f64));
        unsafe {
            let (a, b) = (AXValueCreate(kAXValueTypeCGPoint, &p as *const _ as *const c_void), AXValueCreate(kAXValueTypeCGSize, &s as *const _ as *const c_void));
            // Дважды: у края экрана окно сначала не принимает новый размер.
            let r = self.set("AXSize", b as CFTypeRef) & self.set("AXPosition", a as CFTypeRef) & self.set("AXSize", b as CFTypeRef);
            CFRelease(a as CFTypeRef);
            CFRelease(b as CFTypeRef);
            r
        }
    }
    fn set(&self, name: &str, v: CFTypeRef) -> bool {
        let n = CFString::new(name);
        unsafe { AXUIElementSetAttributeValue(self.0, n.as_concrete_TypeRef(), v) == kAXErrorSuccess }
    }
    pub fn set_flag(&self, name: &str, on: bool) -> bool {
        self.set(name, CFBoolean::from(on).as_CFTypeRef())
    }
    pub fn can_set(&self, name: &str) -> bool {
        let (n, mut b) = (CFString::new(name), 0u8);
        unsafe { AXUIElementIsAttributeSettable(self.0, n.as_concrete_TypeRef(), &mut b as *mut u8 as *mut _) == kAXErrorSuccess && b != 0 }
    }
    pub fn act(&self, name: &str) -> bool {
        let n = CFString::new(name);
        unsafe { AXUIElementPerformAction(self.0, n.as_concrete_TypeRef()) == kAXErrorSuccess }
    }
    pub fn window_id(&self) -> u32 {
        let mut id = 0;
        unsafe { _AXUIElementGetWindow(self.0, &mut id) };
        id
    }
    pub fn windows(&self) -> Vec<Ax> {
        self.list("AXWindows")
    }
    /// Имя элемента так, как его прочёл бы человек.
    pub fn name(&self) -> String {
        for a in ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp"] {
            let t = self.text(a).trim().to_string();
            if !t.is_empty() {
                return t;
            }
        }
        self.child("AXTitleUIElement").map(|t| t.text("AXValue").trim().to_string()).unwrap_or_default()
    }
    /// Вид элемента теми же словами, что в Windows: по ним работают защита и подсказки модели.
    pub fn kind(&self) -> &'static str {
        let (role, sub) = (self.text("AXRole"), self.text("AXSubrole"));
        match (role.as_str(), sub.as_str()) {
            (_, "AXTabButton") => "TabItem",
            (_, "AXSecureTextField") => "Edit",
            ("AXButton" | "AXDisclosureTriangle", _) => "Button",
            ("AXMenuButton" | "AXPopUpButton" | "AXComboBox", _) => "ComboBox",
            ("AXLink", _) => "Hyperlink",
            ("AXTextField" | "AXTextArea" | "AXSearchField", _) => "Edit",
            ("AXMenuItem" | "AXMenuBarItem", _) => "MenuItem",
            ("AXCheckBox" | "AXSwitch", _) => "CheckBox",
            ("AXRadioButton", _) => "RadioButton",
            ("AXRow" | "AXCell", _) => "ListItem",
            ("AXHeading", _) => "Heading",
            ("AXStaticText", _) => "Text",
            ("AXWebArea", _) => "Document",
            ("AXWindow" | "AXSheet", _) => "Window",
            ("AXGroup" | "AXSplitGroup", _) => "Group",
            ("AXScrollArea" | "AXLayoutArea", _) => "Pane",
            ("AXImage", _) => "Image",
            ("AXTable" | "AXOutline" | "AXList", _) => "List",
            ("", _) => "Unknown",
            _ => "Custom",
        }
    }
    pub fn secret(&self) -> bool {
        self.text("AXSubrole") == "AXSecureTextField"
    }
}

const CLICKABLE: [&str; 11] = ["Button", "Hyperlink", "MenuItem", "TabItem", "ListItem", "CheckBox", "RadioButton", "Edit", "ComboBox", "Document", "Image"];

/// Элементы и видимый текст окна; порядок — как в дереве, содержимое страницы раньше панелей браузера.
pub fn read(window: &Ax, browser: bool) -> (Vec<Element>, Vec<String>) {
    let bounds = window.frame().unwrap_or([i32::MIN / 2, i32::MIN / 2, i32::MAX, i32::MAX]);
    let inside_window = |x: i32, y: i32| x >= bounds[0] && y >= bounds[1] && x as i64 <= bounds[0] as i64 + bounds[2] as i64 && y as i64 <= bounds[1] as i64 + bounds[3] as i64;
    let (mut page, mut rest, mut texts): (Vec<Element>, Vec<Element>, Vec<String>) = (vec![], vec![], vec![]);
    let mut stack = vec![(window.clone(), false)];
    let (end, mut seen) = (Instant::now() + Duration::from_secs(4), 0);
    while let Some((e, inside)) = stack.pop() {
        seen += 1;
        if page.len() + rest.len() >= 400 || seen > 4000 || Instant::now() > end {
            break;
        }
        let k = e.kind();
        let f = e.frame().unwrap_or([0; 4]);
        let (x, y) = (f[0] + f[2] / 2, f[1] + f[3] / 2);
        let shown = f[2] > 0 && f[3] > 0 && inside_window(x, y);
        // Невидимую ветку с размерами дальше не читаем: в длинных списках таких тысячи.
        if f[2] > 0 && f[3] > 0 && (f[0] > bounds[0].saturating_add(bounds[2]) || f[1] > bounds[1].saturating_add(bounds[3]) || f[0] + f[2] < bounds[0] || f[1] + f[3] < bounds[1]) {
            continue;
        }
        let inside = inside || (browser && k == "Document" && shown);
        if shown && k == "Text" {
            let t = e.text("AXValue").trim().to_string();
            if texts.len() < 25 && (1..=160).contains(&t.chars().count()) && t.chars().any(char::is_alphanumeric) && !texts.contains(&t) {
                texts.push(t);
            }
        } else if shown && CLICKABLE.contains(&k) && !(browser && k == "Document") {
            let mut name = e.name();
            if name.is_empty() && ["ListItem", "Hyperlink", "Button"].contains(&k) {
                name = inner(&e, 3); // у строк списков имя лежит в тексте внутри
            }
            if name.is_empty() && k == "ComboBox" {
                name = e.text("AXValue");
            }
            if name.is_empty() && k == "Edit" {
                name = "поле ввода".into();
            }
            let name = name.trim().to_string();
            if !name.is_empty() {
                let into = if inside { &mut page } else { &mut rest };
                let el = Element { password: e.secret(), kind: k.into(), x, y, name, ..Default::default() };
                match into.last_mut().filter(|l| l.name == el.name) {
                    Some(l) => *l = el, // строка и ссылка в ней — одно и то же
                    None => into.push(el),
                }
            }
        }
        stack.extend(e.list("AXChildren").into_iter().rev().map(|c| (c, inside)));
    }
    page.extend(rest);
    (page, texts)
}

fn inner(e: &Ax, deep: usize) -> String {
    for c in e.list("AXChildren").into_iter().take(8) {
        let t = if c.kind() == "Text" { c.text("AXValue") } else { c.name() };
        if !t.trim().is_empty() {
            return t;
        }
        if deep > 0 {
            let t = inner(&c, deep - 1);
            if !t.is_empty() {
                return t;
            }
        }
    }
    String::new()
}
