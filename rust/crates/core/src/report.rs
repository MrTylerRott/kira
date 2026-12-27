//! «Сообщить о баге»: готовит обращение на GitHub. Сама Кира ничего не отправляет: открывается страница, где человек видит
//! весь текст и нажимает кнопку сам. От спама защищает GitHub: писать может только вошедший, а форма требует заполнить поля.

use crate::ru::cut;
use crate::rx;
use std::path::Path;

pub const REPO: &str = "MrTylerRott/kira";
/// Длиннее адреса GitHub не принимает. Русская буква в адресе занимает шесть знаков.
const LONGEST: usize = 7000;

/// Журнал без личного: чужим глазам не нужны слова человека, имена файлов, адреса и ключи.
pub fn clean(text: &str, home: &Path) -> String {
    let user = home.ancestors().filter_map(|p| p.parent().and_then(|x| x.file_name()).filter(|n| ["Users", "home"].iter().any(|u| n.eq_ignore_ascii_case(u))).and(p.file_name())).next().map(|n| n.to_string_lossy().into_owned());
    let mut out = vec![];
    for line in text.lines() {
        if [" просьба: ", " ответ: "].iter().any(|w| line.contains(w)) {
            continue;
        }
        let mut s = rx!(r"[A-Za-z]:\\[^\r\n«»]*|(?<![\w.])/(?:Users|home|Volumes|tmp|var|private|media|mnt)/[^\r\n«»]*").replace_all(line, "[путь]").into_owned();
        s = rx!(r"«[^»]*»").replace_all(&s, "«…»").into_owned();
        s = rx!(r#""[^"]*""#).replace_all(&s, "\"…\"").into_owned();
        s = rx!(r"[\w.+-]+@[\w-]+\.[\w.-]+").replace_all(&s, "[почта]").into_owned();
        s = rx!(r"(?<![\d.])\d{1,3}(?:\.\d{1,3}){3}(?![\d.])").replace_all(&s, "[адрес]").into_owned();
        s = rx!(r"(?i)(?<![\w:])(?:[0-9a-f]{0,4}:){3,7}[0-9a-f]{0,4}(?![\w:])").replace_all(&s, "[адрес]").into_owned();
        s = rx!(r"[A-Za-z0-9_\-]{24,}").replace_all(&s, "[ключ]").into_owned();
        if let Some(u) = user.as_deref().filter(|u| u.chars().count() > 2) {
            s = s.replace(u, "[имя]");
        }
        out.push(cut(&s, 300));
    }
    out.join("\n")
}

/// Конец журнала для обращения.
pub fn journal(home: &Path) -> String {
    let text = std::fs::read(home.join("log.txt")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    clean(&all[all.len().saturating_sub(120)..].join("\n"), home)
}

fn quoted(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Адрес страницы с заполненной формой.
pub fn page(what: &str, steps: &str, system: &str) -> Result<String, String> {
    let what = what.trim();
    if what.chars().filter(|c| c.is_alphanumeric()).count() < 15 {
        return Err("Опишите чуть подробнее, что случилось: хотя бы одним предложением.".into());
    }
    let title = cut(what.lines().next().unwrap_or(what), 80);
    let build = |n: usize| {
        let part = |t: &str| quoted(&cut(t.trim(), n));
        format!("https://github.com/{REPO}/issues/new?template=bug.yml&title={}&what={}&steps={}&version={}&system={}", quoted(&title), part(what), part(steps), quoted(env!("CARGO_PKG_VERSION")), quoted(system))
    };
    // Слишком длинное обрезаем: остальное человек допишет на странице.
    Ok([4000, 2000, 1000, 500, 300].into_iter().map(build).find(|u| u.len() <= LONGEST).unwrap_or_else(|| build(150)))
}

/// Система без имён: «Windows 11 (26100), x86_64».
pub fn system() -> String {
    format!("{}, {}", sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()), std::env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_personal_leaves() {
        let home = Path::new("/Users/anna/Library/Application Support/Kira");
        let raw = "2026-12-27 10:00:00 INFO просьба: позвони маме\n2026-12-27 10:00:01 INFO ответ: набираю\n2026-12-27 10:00:02 INFO файл /Users/anna/Documents/зарплата.xlsx не открылся\n2026-12-27 10:00:03 WARN не вошли как anna.k@example.com с 203.0.113.7 и 2001:db8::1, ключ sk-ant-abcdefghijklmnopqrstuvwxyz0123\n2026-12-27 10:00:04 INFO открыто «Банк — Анна», C:\\Users\\Anna\\секрет.txt\n2026-12-27 10:00:05 INFO голос: фраза готова за 0.4 с";
        let s = clean(raw, home);
        for x in ["маме", "набираю", "зарплата", "anna", "Anna", "203.0", "2001:db8", "sk-ant", "Банк", "секрет"] {
            assert!(!s.contains(x), "осталось «{x}»:\n{s}");
        }
        assert!(s.contains("10:00:05 INFO голос: фраза готова за 0.4 с") && s.lines().count() == 4, "{s}");
    }
    #[test]
    fn the_page_is_filled_in() {
        assert!(page("не работает", "", "x").is_err());
        let u = page("Кира не отвечает на просьбу открыть Телеграм", "Сказать «открой Телеграм»", "macOS 26, aarch64").unwrap();
        assert!(u.starts_with("https://github.com/MrTylerRott/kira/issues/new?template=bug.yml&title=%D0%9A") && u.contains("&system=macOS%2026") && !u.contains(' '), "{u}");
        assert!(page(&"Очень длинное описание. ".repeat(900), &"шаг ".repeat(900), "x").unwrap().len() <= LONGEST);
    }
}
