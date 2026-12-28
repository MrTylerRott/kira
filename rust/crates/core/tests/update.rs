//! Обновление с любой прежней версии, в том числе через несколько: настройки и записи остаются на месте.
use kira_core::{config, extras, migrate};

/// Файлы настроек, какими их оставляли прежние версии. Новую версию выпустили — добавить её файл сюда.
const OLD: [(&str, &str); 9] = [
    ("0.1.0", "name = \"Ассистент\"\n[model]\nurl = \"http://127.0.0.1:8080/v1\"\nmodel = \"\"\n[voice]\nmicrophone = \"Focusrite, Windows WASAPI\"\nspeak = true\n"),
    ("0.4.0", "# мой комментарий\nname = \"Кира\"\n[model]\nurl = \"\"\nlight = \"on\"\nhard = \"think\"\nlight_file = 'D:\\Models\\q.gguf'\n[voice]\nvoice = \"dmitri\"\nspeed = 1.3\n[safety]\nconfirm_seconds = 30\n"),
    ("1.0 без кружка", "name = \"Кира\"\n[voice]\nvoice = \"f3\"\n[ui]\ntheme = \"dark\"\npill = false\n"),
    ("1.0 с возможностями", "name = \"Мия\"\n[model]\nlight = \"off\"\n[ui]\norb = \"auto\"\norb_at = [100, 200]\n[extra]\non = [\"memory\", \"reminders\"]\ndocuments = ['D:\\Docs']\n"),
    ("1.4.0", "format = 2\nname = \"Кира\"\n[model]\ncli = \"codex/gpt-6.2-sol\"\n[voice]\nvoice = \"anna\"\n"),
    ("1.4.0, голос выбран", "format = 2\nname = \"Кира\"\n[voice]\nvoice = \"olga\"\n"),
    ("1.7.0", "format = 3\nname = \"Кира\"\n[voice]\nvoice = \"dmitri\"\nvoice_en = \"emma\"\n"),
    ("1.7.0, голос выбран", "format = 3\nname = \"Кира\"\n[voice]\nvoice = \"ivan\"\n"),
    ("с чужими строками", "name = \"Кира\"\nmystery = 5\n[future]\nthing = \"да\"\n[voice]\nspeak = false\n"),
];

#[test]
fn any_old_version_updates_at_once() {
    for (version, text) in OLD {
        let dir = tempfile::tempdir().unwrap();
        let p = |f: &str| dir.path().join(f);
        std::fs::write(p("settings.toml"), text).unwrap();
        std::fs::write(p("memory.json"), r#"[{"id":1,"text":"Рабочая папка на диске D","at":1}]"#).unwrap();
        std::fs::write(p("reminders.json"), r#"[{"id":7,"at":4102444800,"text":"про чай"}]"#).unwrap(); // без новых полей
        migrate::run(dir.path()).unwrap();
        let c = config::load(dir.path()).unwrap();
        let now = std::fs::read_to_string(p("settings.toml")).unwrap();
        assert!(now.contains(&format!("format = {}", migrate::latest())), "{version}: {now}");
        assert_eq!(extras::memory::Memory::open(dir.path()).all().len(), 1, "{version}");
        assert_eq!(extras::remind::Reminders::open(dir.path()).all()[0].text, "про чай", "{version}");
        // Копия прежних файлов — слово в слово.
        let copy = migrate::copies(dir.path()).pop().unwrap();
        assert_eq!(std::fs::read_to_string(copy.join("settings.toml")).unwrap(), text, "{version}");
        match version {
            "0.1.0" => assert!(c.name == "Ассистент" && c.url.is_empty() && c.voice == "maria" && c.microphone.starts_with("Focusrite")),
            "0.4.0" => assert!(c.voice == "maxim" && c.speed == 1.3 && c.confirm_seconds == 30.0 && c.light == "on" && c.light_file.ends_with("q.gguf") && now.contains("мой комментарий")),
            "1.4.0" => assert!(c.voice == "maria" && c.cli == "codex/gpt-6.2-sol"),
            "1.4.0, голос выбран" => assert_eq!(c.voice, "olga"),
            "1.7.0" => assert!(c.voice == "maxim" && c.voice_en == "emma"),
            "1.7.0, голос выбран" => assert_eq!(c.voice, "ivan"),
            "1.0 без кружка" => assert!(c.voice == "maria" && c.orb == "tray" && c.theme == "dark" && !now.contains("pill")),
            "1.0 с возможностями" => assert!(c.name == "Мия" && c.has("memory") && c.has("reminders") && !c.has("game") && c.orb_at == Some((100, 200)) && c.docs.len() == 1),
            _ => assert!(!c.speak && now.contains("mystery = 5") && now.contains("thing = \"да\"")),
        }
        // Второй запуск ничего не меняет и новых копий не делает.
        migrate::run(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(p("settings.toml")).unwrap(), now, "{version}");
        assert_eq!(migrate::copies(dir.path()).len(), 1);
    }
}

#[test]
fn newer_data_and_first_run_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    migrate::run(dir.path()).unwrap(); // папка пуста
    let c = config::load(dir.path()).unwrap();
    assert_eq!(c.voice, "maria");
    migrate::run(dir.path()).unwrap();
    assert!(migrate::copies(dir.path()).is_empty(), "свежей установке обновлять нечего");
    let path = dir.path().join("settings.toml");
    let text = std::fs::read_to_string(&path).unwrap().replace(&format!("format = {}", migrate::latest()), "format = 999");
    std::fs::write(&path, &text).unwrap();
    migrate::run(dir.path()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "вернулись на старую версию — данные новой целы");
    assert!(config::load(dir.path()).is_ok());
}
