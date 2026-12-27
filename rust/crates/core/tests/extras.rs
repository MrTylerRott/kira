//! Возможности по желанию: разбор просьб, время, файлы. Без модели и без окна.
use chrono::{NaiveDate, NaiveDateTime, Timelike};
use kira_core::extras::*;
use kira_core::screen::Game;
use std::time::{Duration, Instant};

fn at(y: i32, mo: u32, d: u32, h: u32, m: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, m, 0).unwrap()
}
/// Четверг, 24 декабря 2026, 14:07.
fn now() -> NaiveDateTime {
    at(2026, 12, 24, 14, 7)
}

#[test]
fn reminder_time_is_understood() {
    let t = |s: &str| match remind::parse(s, now()) {
        Some(remind::Ask::Set(n)) => (n.at, n.text, n.every),
        x => panic!("{s}: {x:?}"),
    };
    let d = |d, h, m| at(2026, 12, d, h, m);
    for (said, when, text, every) in [
        ("Через 20 минут напомни про чай", d(24, 14, 27), "про чай", ""),
        ("Напомни мне через двадцать минут про чай.", d(24, 14, 27), "про чай", ""),
        ("Напомни через полчаса выключить духовку", d(24, 14, 37), "выключить духовку", ""),
        ("Напомни через час двадцать минут позвонить", d(24, 15, 27), "позвонить", ""),
        ("Напомни через полтора часа", d(24, 15, 37), "", ""),
        ("Напомни завтра в девять позвонить маме", d(25, 9, 0), "позвонить маме", ""),
        ("Напомни завтра в 9:30 позвонить маме", d(25, 9, 30), "позвонить маме", ""),
        ("Напомни позвонить маме завтра в девять тридцать", d(25, 9, 30), "позвонить маме", ""),
        ("Напомни в 18:30 забрать посылку", d(24, 18, 30), "забрать посылку", ""),
        ("Напомни в восемь вечера про таблетки", d(24, 20, 0), "про таблетки", ""),
        ("Напомни в восемь про таблетки", d(24, 20, 0), "про таблетки", ""),
        ("Напомни в 3 часа про встречу", d(24, 15, 0), "про встречу", ""),
        ("Напомни в половине седьмого, что пора ужинать", d(24, 18, 30), "пора ужинать", ""),
        ("Напомни в полдень поесть", d(25, 12, 0), "поесть", ""),
        ("Напомни послезавтра утром купить хлеб", d(26, 9, 0), "купить хлеб", ""),
        ("Напомни завтра купить 5 яиц", d(25, 9, 0), "купить 5 яиц", ""),
        ("Напомни в понедельник в 10 утра про отчёт", d(28, 10, 0), "про отчет", ""),
        ("Напомни 31 декабря в 23:00 открыть шампанское", d(31, 23, 0), "открыть шампанское", ""),
        ("Напомни пятого января в полдень про билеты", at(2027, 1, 5, 12, 0), "про билеты", ""),
        ("Каждый день в 18:30 напоминай про зарядку", d(24, 18, 30), "про зарядку", "day"),
        ("Напоминай каждое утро пить воду", d(25, 9, 0), "пить воду", "day"),
        ("Напоминай по будням в 9 утра про планёрку", d(25, 9, 0), "про планерку", "workday"),
        ("Напоминай каждую пятницу в 17:00 сдать отчёт", d(25, 17, 0), "сдать отчет", "week"),
        ("Разбуди меня в семь утра", d(25, 7, 0), "пора вставать", ""),
        ("Поставь будильник на семь тридцать", d(24, 19, 30), "пора вставать", ""),
        ("Поставь таймер на 10 минут", d(24, 14, 17), "", ""),
        ("Таймер на полтора часа", d(24, 15, 37), "", ""),
        ("Поставь напоминание на завтра в десять проверить почту", d(25, 10, 0), "проверить почту", ""),
    ] {
        assert_eq!(t(said), (when, text.to_string(), every), "{said}");
    }
}

#[test]
fn reminder_words_and_what_is_not_a_reminder() {
    use remind::Ask;
    let p = |s: &str| remind::parse(s, now());
    assert_eq!(p("Какие у меня напоминания?"), Some(Ask::List));
    assert_eq!(p("Сколько осталось?"), Some(Ask::Left));
    assert_eq!(p("Отмени напоминание про чай"), Some(Ask::Cancel("чай".into())));
    assert_eq!(p("Отмени таймер"), Some(Ask::Cancel("таймер".into())));
    assert_eq!(p("Отмени все напоминания"), Some(Ask::CancelAll));
    assert_eq!(p("Отложи на пятнадцать минут"), Some(Ask::Snooze(900)));
    assert_eq!(p("Отложи"), Some(Ask::Snooze(600)));
    assert_eq!(p("Напомни про чай"), Some(Ask::When));
    for s in ["Открой калькулятор", "Какая завтра погода?", "Расскажи про напоминания в древнем Риме", "Во сколько завтра восход?", "Повтори", "Напомни, кто написал «Войну и мир»", "Напомни, как зовут того актёра", "Поставь громкость на 30", "Найди в интернете таймер для яиц", "Стоп"] {
        assert_eq!(p(s), None, "{s}");
    }
}

#[test]
fn reminders_survive_restart_and_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let r = remind::Reminders::open(dir.path());
    let t0 = remind::unix(at(2026, 12, 25, 9, 0)); // пятница
    r.add(t0, "планёрка", "workday", false).unwrap();
    r.add(t0 + 60, "чай", "", false).unwrap();
    r.add(t0 + 90, "", "", true).unwrap();
    let r = remind::Reminders::open(dir.path()); // программу перезапустили
    assert_eq!(r.all().len(), 3);
    assert!(r.due(t0 - 1).is_empty());
    let due = r.due(t0 + 61);
    assert_eq!(due.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["планёрка", "чай"]);
    let left = r.all();
    assert_eq!(left.len(), 2);
    // после пятницы — понедельник, и снова ровно в девять
    assert_eq!(remind::local(left[1].at), at(2026, 12, 28, 9, 0));
    assert_eq!(remind::call_out(&due[1], 0), "Напоминаю: чай.");
    assert!(remind::call_out(&due[1], 4000).starts_with("Пока меня не было"));
    assert_eq!(r.find("таймер").len(), 1);
    assert_eq!(r.find("про планерку").len(), 1);
    assert_eq!(remind::span(5400), "1 час 30 минут");
    assert_eq!(remind::said(at(2026, 12, 25, 9, 5), now()), "завтра в 9:05");
    assert_eq!(remind::local(remind::unix(now())).minute(), 7);
}

#[test]
fn memory_keeps_only_what_was_asked() {
    use memory::Ask;
    assert_eq!(memory::parse("Запомни, что рабочая папка на диске D."), Some(Ask::Add("рабочая папка на диске D".into())));
    assert_eq!(memory::parse("Запомни: мою собаку зовут Рекс"), Some(Ask::Add("мою собаку зовут Рекс".into())));
    assert_eq!(memory::parse("Запомни."), Some(Ask::Empty));
    assert_eq!(memory::parse("Что ты обо мне помнишь?"), Some(Ask::List));
    assert_eq!(memory::parse("Забудь всё"), Some(Ask::Clear));
    assert_eq!(memory::parse("Забудь про собаку"), Some(Ask::Forget("собаку".into())));
    for s in ["Забудь об этом", "Я запомнил", "Открой память компьютера", "Забудь команду начинаем работу"] {
        assert_eq!(memory::parse(s), None, "{s}");
    }
    let dir = tempfile::tempdir().unwrap();
    let m = memory::Memory::open(dir.path());
    assert!(m.add("пароль от почты 1234").is_err());
    m.add("рабочая папка на диске D").unwrap();
    m.add("мою собаку зовут Рекс").unwrap();
    m.add("Мою собаку зовут Рекс").unwrap(); // то же самое — одна запись
    let m = memory::Memory::open(dir.path());
    assert_eq!(m.all().len(), 2);
    assert_eq!(m.find("рабочую папку")[0].text, "Рабочая папка на диске D");
    assert!(m.find("погоду").is_empty());
    assert!(m.told("открой рабочую папку").starts_with("- Рабочая папка"), "похожее на просьбу — первым");
    // Испорченный файл не затирается.
    std::fs::write(dir.path().join("memory.json"), "{oops").unwrap();
    assert!(memory::Memory::open(dir.path()).all().is_empty() && std::fs::read_dir(dir.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".bad")));
}

#[test]
fn own_commands_are_made_by_voice() {
    use own::Ask;
    let say = |v: &[&str]| v.iter().map(|t| own::Step { kind: "say".into(), text: t.to_string() }).collect::<Vec<_>>();
    assert_eq!(own::parse("Когда я скажу «начинаем работу», открой Хром и Телеграм."), Some(Ask::Make("начинаем работу".into(), say(&["открой Хром", "открой Телеграм"]))));
    assert_eq!(own::parse("Когда я скажу начинаем работу, открой хром, открой почту и поставь громкость 30"), Some(Ask::Make("начинаем работу".into(), say(&["открой хром", "открой почту", "поставь громкость 30"]))));
    assert_eq!(own::parse("Когда я скажу кино открой стим и потом выключи звук"), Some(Ask::Make("кино".into(), say(&["открой стим", "выключи звук"]))));
    assert_eq!(own::parse("Добавь команду вечер: включи музыку"), Some(Ask::Make("вечер".into(), say(&["включи музыку"]))));
    assert_eq!(own::parse("Какие у меня команды?"), Some(Ask::List));
    assert_eq!(own::parse("Удали команду вечер"), Some(Ask::Drop("вечер".into())));
    assert_eq!(own::parse("Открой командную строку"), None);
    for bad in ["стоп", "да", "нет", "подтверждаю", "спасибо", "а"] {
        assert!(own::fit(bad).is_err(), "{bad}");
    }
    let dir = tempfile::tempdir().unwrap();
    let c = own::Commands::open(dir.path());
    c.save(None, "Начинаем работу", say(&["открой хром"])).unwrap();
    assert!(c.save(None, "начинаем работу!", say(&["открой хром"])).is_err(), "две одинаковые фразы");
    assert!(c.find("Начинаем работу.").is_some() && c.find("начинаю работу").is_some());
    assert!(c.find("начинаем").is_none() && c.find("заканчиваем работу").is_none() && c.find("начинаем работу завтра").is_none());
}

#[test]
fn dictation_words() {
    use dictate::{pieces, starts, Piece::*};
    let t = |s: &str| Text(s.to_string());
    assert!(starts("Начни диктовку") && starts("Диктовка.") && !starts("Что такое диктовка?") && !starts("Диктор на радио"));
    assert_eq!(pieces("Добрый день, коллеги."), [t("Добрый день, коллеги.")]);
    assert_eq!(pieces("Новый абзац."), [Line(2)]);
    assert_eq!(pieces("Всё готово. Новый абзац. С уважением, Иван."), [t("Всё готово."), Line(2), t("С уважением, Иван.")]);
    assert_eq!(pieces("Первое новая строка второе"), [t("Первое"), Line(1), t("второе")]);
    assert_eq!(pieces("Удали последнее."), [Undo]);
    assert_eq!(pieces("Удали слово"), [Word]);
    assert_eq!(pieces("Запятая."), [t(",")]);
    assert_eq!(pieces("Конец диктовки."), [End]);
    assert_eq!(pieces("Стоп."), [End]);
    assert_eq!(pieces("Это конец диктовки не близко"), [t("Это конец диктовки не близко")]);
}

#[test]
fn selected_text_requests() {
    use select::{parse, Ask};
    for s in ["Переведи", "Переведи это на немецкий", "Сократи это", "Сделай короче", "Исправь ошибки", "Исправь ошибки в тексте", "Перепиши вежливее", "Сделай текст официальнее"] {
        assert!(matches!(parse(s), Some(Ask::Change { .. })), "{s}: {:?}", parse(s));
    }
    for s in ["Ответь вежливо", "Ответь на это письмо", "Напиши ответ на это сообщение, что я занят"] {
        assert!(matches!(parse(s), Some(Ask::Write { .. })), "{s}: {:?}", parse(s));
    }
    for s in ["Объясни это", "О чём этот текст?", "Перескажи"] {
        assert!(matches!(parse(s), Some(Ask::Tell { .. })), "{s}: {:?}", parse(s));
    }
    assert_eq!(parse("Прочитай выделенное"), Some(Ask::Read));
    for s in ["Переведи деньги Анне", "Объясни, почему небо голубое", "Переведи в сон компьютер", "Прочитай новости", "Исправь мои настройки сети", "Как перевести текст?", "Сделай тише"] {
        assert_eq!(parse(s), None, "{s}");
    }
    let long = "Первое предложение. Второе предложение!\nТретий абзац без точки\n\nПоследний.".repeat(40);
    let p = select::parts(&long, 300);
    assert_eq!(p.concat(), long, "ни буквы не потеряно");
    assert!(p.iter().all(|x| x.chars().count() <= 300) && p.len() > 5);
    assert_eq!(select::parts(&"а".repeat(1000), 300).concat().chars().count(), 1000);
}

#[test]
fn sight_game_and_undo_phrases() {
    for s in ["Что за ошибка на экране?", "Что на экране?", "Опиши картинку", "Посмотри на экран и скажи, что делать", "Что изображено на картинке?", "Что тут написано?", "Сколько людей на фото?"] {
        assert!(sight::parse(s), "{s}");
    }
    for s in ["Сделай скриншот", "Открой экранную лупу", "Какая погода?", "Убавь яркость экрана", "Как увеличить шрифт на экране?", "Как открыть вкладку в новом окне?", "Что такое ошибка выжившего?"] {
        assert!(!sight::parse(s), "{s}");
    }
    assert_eq!((game::parse("Включи игровой режим"), game::parse("Выключи игровой режим"), game::parse("Верни модель"), game::parse("Включи игру")), (Some(true), Some(false), Some(false), None));
    for s in ["Верни как было", "Верни всё назад", "Отмени последнее действие", "Отмени, что ты сделала"] {
        assert!(undo::asked(s), "{s}");
    }
    assert!(!undo::asked("Отмени") && !undo::asked("Верни закрытую вкладку") && !undo::asked("Верни звук"));
}

#[test]
fn game_must_stay_on_screen_and_really_close() {
    use game::{Step, Watch};
    let g = |pid, name: &str| Some(Game { pid, name: name.into() });
    let (mut w, t) = (Watch::default(), Instant::now());
    let s = |n| t + Duration::from_secs(n);
    assert_eq!(w.step(g(1, "chrome"), |_| true, s(0)), Step::Same);
    assert_eq!(w.step(g(1, "chrome"), |_| true, s(60)), Step::Same, "браузер во весь экран — не игра");
    assert_eq!(w.step(g(2, "witcher3"), |_| true, s(61)), Step::Same);
    assert_eq!(w.step(None, |_| true, s(63)), Step::Same); // мелькнула заставка
    assert_eq!(w.step(g(2, "witcher3"), |_| true, s(70)), Step::Same);
    assert_eq!(w.step(g(2, "witcher3"), |_| true, s(79)), Step::Start("witcher3".into()));
    assert_eq!(w.step(None, |_| true, s(400)), Step::Same, "свернули — игра ещё занимает память");
    assert_eq!(w.step(None, |_| false, s(401)), Step::Same);
    assert_eq!(w.step(None, |_| false, s(425)), Step::End);
    assert_eq!(w.step(None, |_| false, s(430)), Step::Same);
}

fn zip(path: &std::path::Path, files: &[(&str, &str)]) {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (n, t) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn answers_are_found_in_documents() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = |n: &str| dir.path().join(n);
    zip(&p("Договор аренды.docx"), &[("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Договор аренды квартиры</w:t></w:r></w:p><w:p><w:r><w:t>Арендная плата составляет 45&#160;000 рублей в месяц &amp; вносится до пятого числа.</w:t></w:r></w:p></w:body></w:document>")]);
    zip(&p("Расходы.xlsx"), &[("xl/sharedStrings.xml", "<sst><si><t>Интернет</t></si><si><t>Электричество</t></si></sst>"), ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>650</v></c></row><row r=\"2\"><c r=\"A2\" t=\"s\"><v>1</v></c><c r=\"B2\"><v>2140</v></c></row></sheetData></worksheet>")]);
    std::fs::write(p("гарантия.txt"), encoding_rs::WINDOWS_1251.encode("Гарантия на холодильник действует два года со дня покупки.").0).unwrap();
    std::fs::write(p("письмо.rtf"), r"{Xrtf1XansiXansicpg1251{Xfonttbl{Xf0 Arial;}}Xf0 X'cfX'f0X'e8X'e2X'e5X'f2, Xu1082?Xu1086?Xu1090?!Xpar}".replace("X", "\\")).unwrap();
    std::fs::write(p("page.html"), "<html><script>var x='гарантия'</script><p>Рецепт&nbsp;борща: свёкла</p></html>").unwrap();
    std::fs::write(p("сломан.docx"), "не архив").unwrap();
    std::fs::write(p("сломан.pdf"), "%PDF-1.4 мусор").unwrap();
    std::fs::write(p("photo.jpg"), "гарантия").unwrap();
    let d = docs::Docs::open(home.path());
    assert!(!d.ready());
    d.refresh(&[dir.path().into()]);
    let l = d.look();
    assert_eq!((l.files, l.failed, d.ready()), (7, 2, true));
    let first = |q: &str| d.search(q, 5).first().map(|h| (h.path.file_name().unwrap().to_string_lossy().into_owned(), h.text.clone()));
    let (f, t) = first("сколько мы платим за аренду").unwrap();
    assert!(f == "Договор аренды.docx" && t.contains("45\u{a0}000 рублей") || t.contains("45 000 рублей"), "{f} {t}");
    assert_eq!(first("гарантию на холодильник").unwrap().0, "гарантия.txt");
    let (f, t) = first("электричество").unwrap();
    assert!(f == "Расходы.xlsx" && t.contains("Электричество | 2140"), "{f} {t}");
    assert!(first("привет кот").unwrap().1.contains("Привет, кот!"), "{:?}", first("привет кот"));
    assert_eq!(first("рецепт борща").unwrap().0, "page.html");
    assert!(d.search("квантовая хромодинамика", 5).is_empty());
    // Перезапуск: указатель читается с диска, изменённый файл — заново, удалённый пропадает.
    std::fs::remove_file(p("гарантия.txt")).unwrap();
    std::fs::write(p("новый.md"), "Код домофона 42К7").unwrap();
    let d = docs::Docs::open(home.path());
    d.refresh(&[dir.path().into()]);
    assert!(d.search("холодильник", 5).is_empty() && !d.search("домофон", 5).is_empty());
    d.forget();
    assert!(!home.path().join("documents.idx").exists() && d.search("домофон", 5).is_empty());
}

#[test]
fn questions_about_documents() {
    assert_eq!(docs::parse("Что в моих документах сказано про гарантию?").as_deref(), Some("Что сказано про гарантию?"));
    assert_eq!(docs::parse("Найди в моих файлах договор аренды").as_deref(), Some("договор аренды"));
    assert!(docs::parse("В каком файле записан код домофона?").is_some() && docs::parse("По документам, когда заканчивается аренда?").is_some());
    for s in ["Открой документы", "Удали папку в документах", "Создай файл в документах", "Найди файл отчёт", "Какая погода?"] {
        assert_eq!(docs::parse(s), None, "{s}");
    }
    let hits: Vec<docs::Hit> = ["a.txt", "b.txt"].iter().map(|p| docs::Hit { path: p.into(), text: "x".into(), score: 1.0 }).collect();
    let (t, f) = docs::answer("Два года.\nФайл 2", &hits).unwrap();
    assert_eq!((t.as_str(), f[0].to_str().unwrap()), ("Два года.", "b.txt"));
    assert_eq!(docs::answer("45 000 рублей. (файл 1)", &hits).unwrap().0, "45 000 рублей.");
    assert!(docs::answer("Нет.", &hits).is_none() && docs::answer("нет", &hits).is_none() && docs::answer("В отрывках нет информации.\nнет", &hits).is_none());
    assert_eq!(docs::answer("Просто ответ", &hits).unwrap().1[0].to_str().unwrap(), "a.txt");
}

#[test]
fn picture_is_small_enough_for_the_model() {
    let s = kira_core::screen::Shot { width: 2560, height: 1440, rgb: vec![200; 2560 * 1440 * 3] };
    let j = sight::jpeg(&s).unwrap();
    let i = image::load_from_memory(&j).unwrap();
    assert!(i.width() <= 1600 && i.width() as u64 * i.height() as u64 <= 1_160_000 && (i.width() as f64 / i.height() as f64 - 16.0 / 9.0).abs() < 0.01);
    assert!(sight::data_url(&j).starts_with("data:image/jpeg;base64,/9j/"));
    let dir = tempfile::tempdir().unwrap();
    let m = dir.path().join("Qwen3.5-4B-Q4_K_M.gguf");
    std::fs::write(&m, "x").unwrap();
    assert!(sight::beside(&m).is_none());
    std::fs::write(dir.path().join("mmproj-F16.gguf"), "x").unwrap();
    assert!(sight::beside(&m).unwrap().ends_with("mmproj-F16.gguf"));
    std::fs::write(dir.path().join("other.gguf"), "x").unwrap();
    assert!(sight::beside(&m).is_none(), "чужой файл зрения модели не подходит");
    std::fs::write(dir.path().join("mmproj-Qwen3.5-4B-Q4_K_M.gguf"), "x").unwrap();
    assert!(sight::beside(&m).is_some());
}
