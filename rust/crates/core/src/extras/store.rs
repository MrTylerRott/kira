//! Маленькие файлы с данными человека: память, команды, напоминания. Пишутся целиком и сразу.

pub use kira_guard::keep::{write, Store};

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn next_id(ids: impl Iterator<Item = u64>) -> u64 {
    ids.max().unwrap_or(0) + 1
}

/// «рабочая папка» и «рабочую папку» — одно и то же.
pub fn stems(text: &str) -> Vec<String> {
    const SKIP: [&str; 44] = [
        "что", "как", "где", "это", "мой", "моя", "мои", "мне", "меня", "про", "для", "или", "при", "под", "над", "все", "его", "так", "там", "тут", "ты", "я", "и", "в", "на", "о", "об", "по", "с", "из", "у", "к", "а", "не", "за", "от", "до", "ли", "бы", "же", "the", "and", "of", "to",
    ];
    static RU: std::sync::LazyLock<rust_stemmers::Stemmer> = std::sync::LazyLock::new(|| rust_stemmers::Stemmer::create(rust_stemmers::Algorithm::Russian));
    static EN: std::sync::LazyLock<rust_stemmers::Stemmer> = std::sync::LazyLock::new(|| rust_stemmers::Stemmer::create(rust_stemmers::Algorithm::English));
    let low = text.to_lowercase().replace('ё', "е");
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !SKIP.contains(w))
        .map(|w| if w.is_ascii() { EN.stem(w).into_owned() } else { RU.stem(w).into_owned() })
        .collect()
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
