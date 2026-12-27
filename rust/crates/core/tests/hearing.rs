//! Слух на настоящих моделях речи: голос синтезируется, «микрофон» подаёт его кусками. Модели — в KIRA_SPEECH.
use kira_core::core::{strip_name, Voice};
use kira_core::models;
use kira_core::ru::norm;
use kira_core::speech::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

type Heard = Arc<Mutex<Vec<(&'static str, String)>>>;
struct Kit { root: PathBuf, she: Synth, he: Synth, rec: Arc<Recognizer> }

fn kit() -> Option<&'static Kit> {
    static K: OnceLock<Option<Kit>> = OnceLock::new();
    K.get_or_init(|| {
        let root = PathBuf::from(std::env::var("KIRA_SPEECH").ok()?);
        assert!(root.join(models::ASR).exists(), "нет моделей речи в {}", root.display());
        let rec = Arc::new(Recognizer::new(&root).unwrap());
        rec.expect("Кира"); // как программа при запуске, см. app.rs
        Some(Kit { she: Synth::new(&root, 1.0, "f1").unwrap(), he: Synth::new(&root, 1.0, "dmitri").unwrap(), rec, root })
    }).as_ref()
}
fn say(s: &Synth, text: &str, peak: f32) -> Vec<f32> {
    let (a, rate) = s.audio(text).unwrap();
    let a = resample(&a, rate, RATE);
    let top = a.iter().fold(0f32, |m, v| m.max(v.abs()));
    a.iter().map(|v| v / top * peak).collect()
}
/// Кружок движется по голосу: на словах громко, в паузе тихо, шипящие отличаются от гласных.
#[test]
fn orb_follows_the_voice() {
    let tone = |hz: f32| (0..1920).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin() * 0.5).collect::<Vec<f32>>();
    let (low, high) = (loudness(&tone(120.0), 48_000, 0.5), loudness(&tone(6000.0), 48_000, 0.5));
    assert!(low[1] > low[3] * 3.0 && high[3] > high[1] * 3.0, "{low:?} {high:?}");
    assert_eq!(loudness(&[0.0; 1920], 48_000, 0.5), [0.0; 4]);
    assert_eq!(loudness(&[], 48_000, 0.5), [0.0; 4]);
    let Some(k) = kit() else { return };
    let voice = say(&k.she, "Сегодня хорошая погода.", 0.5);
    let steps: Vec<f32> = [voice, still(0.5)].concat().chunks(RATE / 25).map(|c| loudness(c, RATE, 0.5)[0]).collect();
    let words = &steps[..steps.len() - 13];
    assert!(words.iter().filter(|l| **l > 0.4).count() > words.len() / 4, "голос почти не двигает кружок: {words:?}");
    assert!(steps[steps.len() - 11..].iter().all(|l| *l < 0.05), "в тишине кружок движется");
    let turns = words.windows(2).filter(|w| (w[0] - w[1]).abs() > 0.1).count();
    assert!(turns > 8, "движение должно повторять слоги, а не стоять: {words:?}");
}
fn still(s: f64) -> Vec<f32> {
    vec![0.0; (RATE as f64 * s) as usize]
}
/// Отрезки звука и «в это время говорил сам помощник» -> что услышано.
fn listen(k: &Kit, parts: &[(Vec<f32>, bool)]) -> Vec<(&'static str, String)> {
    let got: Heard = Default::default();
    let (a, b) = (got.clone(), got.clone());
    let ears = Ears { on_text: Box::new(move |t, _| a.lock().unwrap().push(("text", t.into()))), on_over: Box::new(move |t, _| b.lock().unwrap().push(("over", t.into()))), on_state: Box::new(|_| {}) };
    let l = Listener::new(k.rec.clone(), Speaker::new(None), "", ears);
    let mut h = Hearing::new(&k.root).unwrap();
    for (audio, ours) in parts {
        for c in audio.chunks(512) {
            let mut c = c.to_vec();
            c.resize(512, 0.0);
            l.take(&mut h, &c, *ours);
        }
    }
    let r = got.lock().unwrap().clone();
    r
}
fn has(v: &[(&str, String)], kind: &str, word: &str) -> bool {
    v.iter().any(|x| x.0 == kind && x.1.to_lowercase().contains(word))
}

#[test]
fn name_and_task_are_heard_even_from_a_quiet_microphone() {
    let Some(k) = kit() else { return eprintln!("пропущено: нет KIRA_SPEECH") };
    for (who, s, name) in [("женский", &k.she, "Кира"), ("мужской", &k.he, "Ассистент")] {
        for peak in [0.5, 0.02, 0.003] {
            let v = listen(k, &[(still(0.5), false), (say(s, &format!("{name}, открой калькулятор."), peak), false), (still(1.2), false)]);
            assert!(v.len() == 1 && v[0].0 == "text", "{who} {peak}: {v:?}");
            let rest = strip_name(&v[0].1, name);
            assert!(rest.as_deref().is_some_and(|r| r.to_lowercase().contains("калькулятор")), "{who} {peak}: {v:?}");
        }
    }
}

#[test]
fn stop_is_heard_over_own_speech_and_a_quick_answer_is_not_lost() {
    let Some(k) = kit() else { return };
    let v = listen(k, &[(still(0.5), true), (say(&k.she, "Отмена.", 0.5), true), (still(1.0), true)]);
    assert!(v.len() == 1 && v[0].0 == "text" && kira_core::instant::stop(&norm(&v[0].1)), "{v:?}");
    // Своя речь к просьбам не относится, а быстрый ответ человека не склеивается с её концом.
    let v = listen(k, &[(say(&k.she, "Привет, чем могу помочь тебе сегодня?", 0.4), true), (say(&k.he, "Открой, пожалуйста, калькулятор.", 0.4), false), (still(1.2), false)]);
    assert!(has(&v, "text", "калькулятор") && !v.iter().any(|x| x.0 == "text" && x.1.to_lowercase().contains("помочь")), "{v:?}");
    let v = listen(k, &[(say(&k.he, "Кира, открой калькулятор.", 0.4), true), (still(1.2), true)]);
    assert!(has(&v, "over", "калькулятор") && !v.iter().any(|x| x.0 == "text"), "{v:?}");
}

#[test]
fn silence_and_noise_are_not_speech() {
    let Some(k) = kit() else { return };
    let mut seed = 7u32;
    let noise: Vec<f32> = (0..RATE * 4).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); (seed as f32 / u32::MAX as f32 - 0.5) * 0.004 }).collect();
    assert!(listen(k, &[(still(3.0), false), (noise, false), (still(1.0), false)]).is_empty());
}

#[test]
fn numbers_are_spoken_as_words() {
    let Some(k) = kit() else { return };
    for (s, text, word) in [(&k.she, "Таймер на 21 минуту.", "минуту"), (&k.he, "Сейчас 14:05.", "пять")] {
        let t = k.rec.text(&say(s, text, 0.5)).to_lowercase();
        assert!(t.contains(word) || t.contains("05") || t.contains("21"), "{text}: {t}");
    }
}

#[test]
fn text_is_cleaned_for_the_voice() {
    assert_eq!(speakable("**Готово** 🎉 [ссылка](https://www.example.com/a?b=1)"), "Готово ссылка (example.com");
    assert_eq!(sentences("Раз. Два! … Три?"), ["Раз.", "Два!", "Три?"]);
    // Список без точек — отдельные фразы, а не одна на минуту; номер не читается сам по себе.
    assert_eq!(sentences("Вот шаги:\n1. Откройте окно\n2. Нажмите **Войти**\n\n- Готово"), ["Вот шаги:", "1. Откройте окно", "2. Нажмите Войти", "- Готово"]);
    let long = "Сначала откройте настройки, потом найдите раздел со звуком, ".repeat(8) + "и всё.";
    let cut = sentences(&long);
    assert!(cut.len() > 2 && cut.iter().all(|p| p.chars().count() <= 180 && p.chars().count() > 5), "{cut:?}");
    assert_eq!(cut.join(" "), long, "слова не теряются");
    assert_eq!(sentences(&"б".repeat(400)).concat().chars().count(), 400);
    let sp = Speaker::new(None);
    sp.say("Привет.");
    assert!(!sp.busy(), "без голоса помощник не говорит");
}

/// Её эхо сверяется с тем, что звучит сейчас, а не с концом длинного ответа.
#[test]
fn echo_is_compared_with_what_sounds_now() {
    let (t, mut s) = (std::time::Instant::now(), Said::default());
    let at = |x: f64| t + std::time::Duration::from_secs_f64(x);
    s.add("Это просто потому, что так удобнее.", at(0.0), 3.0);
    s.add("Дальше расскажу про погоду и дороги.", at(3.2), 3.0);
    let (first, later) = (s.words(at(1.0), 2.0), s.words(at(30.0), 2.0));
    assert!(first.contains("просто потому") && !first.contains("дороги"), "{first}");
    assert_eq!(later, "", "давно сказанное «стопу» не мешает");
    assert!(hers("стоп", &first), "«просто потому» — не «стоп»");
    assert!(!hers("стоп", &s.words(at(6.0), 1.0)) && !hers("хватит", &first));
    assert!(s.words(at(30.0), 60.0).contains("это просто") && s.words(at(30.0), 60.0).ends_with("дороги"));
}

fn wav(p: &std::path::Path) -> Vec<f32> {
    let b = std::fs::read(p).unwrap();
    let rate = u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize;
    let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
    let x: Vec<f32> = b[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    resample(&x, rate, RATE)
}

/// Фраза такой, какой её отдаёт микрофон: шум комнаты, тишина по краям, нарезка на фразы.
fn from_mic(k: &Kit, a: &[f32], seed: &mut u32) -> Vec<f32> {
    let got: Arc<Mutex<Vec<f32>>> = Default::default();
    let g = got.clone();
    let l = Listener::new(k.rec.clone(), Speaker::new(None), "", Ears { on_text: Box::new(|_, _| {}), on_over: Box::new(|_, _| {}), on_state: Box::new(|_| {}) });
    *l.judge.lock().unwrap() = Some(Arc::new(move |a: &[f32], _| { g.lock().unwrap().extend_from_slice(a); true }));
    let mut h = Hearing::new(&k.root).unwrap();
    let mut all = [still(0.5), a.to_vec(), still(1.0)].concat();
    for v in &mut all {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *v += (*seed as f32 / u32::MAX as f32 - 0.5) * 0.004;
    }
    all.resize(all.len().div_ceil(512) * 512, 0.0);
    all.chunks(512).for_each(|c| l.take(&mut h, c, false));
    let r = got.lock().unwrap().clone();
    r
}

/// Хозяин узнаётся, другие люди — нет. Записи людей судим по каждой; синтезатор каждый раз говорит чуть иначе, поэтому у него
/// считаем долю ошибок на многих произнесениях, и каждое произнесение судится отдельно, как в программе.
#[test]
fn owner_is_told_from_others() {
    use kira_core::extras::owner::*;
    let Some(k) = kit() else { return };
    let dir = k.root.join("spk");
    if !dir.join("fangjun-sr-1.wav").exists() { return eprintln!("пропущено: нет записей голосов") }
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("models")).unwrap();
    std::fs::copy(dir.join(models::SPK), root.path().join("models").join(models::SPK)).unwrap();
    let v = Voices::new(&root.path().join("models")).unwrap();
    // Кто, образцы, проверяемые фразы.
    let mut all: Vec<(&str, Vec<Vec<f32>>, Vec<Vec<f32>>)> = [("fangjun", 3, 2), ("leijun", 2, 3), ("liudehua", 2, 2)].into_iter().map(|(n, a, b)| (n, (1..=a).map(|i| wav(&dir.join(format!("{n}-sr-{i}.wav")))).collect(), (1..=b).map(|i| wav(&dir.join(format!("{n}-test-sr-{i}.wav")))).collect())).collect();
    let mut seed = 7;
    // Только голоса из config::VOICES: на незнакомое имя синтезатор молча отвечает голосом f1, и «чужой» был бы тем же самым.
    for voice in ["f1", "f3", "dmitri"] {
        assert!(kira_core::config::VOICES.iter().any(|x| x.0 == voice));
        let s = Synth::new(&k.root, 1.0, voice).unwrap();
        let mut hear = |t: &str| from_mic(k, &say(&s, t, 0.4), &mut seed);
        let learn = READ.iter().map(|t| hear(t)).collect();
        let test = (0..6).flat_map(|_| ["Кира, открой калькулятор.", "Кира, какая сегодня погода?", "Подтверждаю.", "Разрешаю.", "Громче."]).map(|t| hear(t)).collect::<Vec<_>>();
        let all_said = test.len();
        let test: Vec<_> = test.into_iter().filter(|a| !a.is_empty()).collect();
        println!("{voice}: микрофон не отдал {} фраз из {all_said}", all_said - test.len());
        assert!((all_said - test.len()) * 10 <= all_said, "{voice}: фразы теряются до проверки голоса");
        all.push((voice, learn, test));
    }
    // [свои, из них не узнаны], [чужие, из них приняты]
    let (mut mine, mut theirs) = ([0; 2], [0; 2]);
    for (i, (who, learn, _)) in all.iter().enumerate() {
        let prints: Vec<Vec<f32>> = learn.iter().filter_map(|a| v.print(a)).collect();
        for (j, (other, _, test)) in all.iter().enumerate() {
            for t in test {
                let (sec, s) = (spoken(t), score(&prints, &v.print(t).unwrap()));
                let (pass, own) = (s >= bar("m", sec), i == j);
                if pass != own { println!("{who:>9} <- {other:<9} {sec:.1} с  {s:.2} порог {:.2}", bar("m", sec)) }
                assert!(pass == own || i.max(j) >= 3, "ошибка на записях людей: {who} <- {other}");
                let n = if own { &mut mine } else { &mut theirs };
                n[0] += 1;
                n[1] += (pass != own) as usize;
            }
        }
    }
    println!("свои: не узнано {} из {}; чужие: принято {} из {}", mine[1], mine[0], theirs[1], theirs[0]);
    assert!(mine[1] * 10 <= mine[0], "хозяина не узнали");
    assert!(theirs[1] * 50 <= theirs[0], "чужого приняли за хозяина");

    // Запись образца: шесть фраз, чужой голос посреди записи не принимается.
    let o = Owner::open(root.path());
    o.load(&root.path().join("models")).unwrap();
    assert!(o.mine(&all[3].2[0], "m").is_none(), "без образца не судим");
    o.learn(true);
    assert!(matches!(o.teach(&still(0.5)), Learn::Bad(_)));
    assert_eq!(o.teach(&all[3].1[0]), Learn::More(1));
    assert!(matches!(o.teach(&all[5].1[0]), Learn::Bad(_)), "мужской голос посреди записи женского");
    for i in 1..5 { assert_eq!(o.teach(&all[3].1[i]), Learn::More(i + 1)); }
    assert_eq!(o.teach(&all[3].1[5]), Learn::Done);
    let o = Owner::open(root.path());
    o.load(&root.path().join("models")).unwrap();
    assert_eq!((o.known(), o.mine(&all[3].2[0], "m"), o.mine(&all[5].2[0], "m")), (true, Some(true), Some(false)));
    // Чужое короткое «Разрешаю» не подтвердит опасное действие, а обрывок в десятую долю секунды не узнаётся вовсе.
    let theirs = from_mic(k, &say(&Synth::new(&k.root, 1.0, "dmitri").unwrap(), "Разрешаю.", 0.4), &mut seed);
    assert_eq!((o.mine(&theirs, "s"), o.mine(&[still(0.5), all[3].2[0][RATE / 2..RATE * 6 / 10].to_vec(), still(0.5)].concat(), "s")), (Some(false), Some(false)));
    o.forget().unwrap();
    assert!(!o.known());
}

/// Живой голос: ударение и «ё» — по смыслу фразы, незнакомые и английские слова не теряются, речь разборчива.
#[test]
fn live_voice_reads_with_right_stress() {
    use kira_core::live::{russian, sounds, Live};
    assert_eq!(sounds("соб+ака").join(" "), "s o0 b a1 k a0");
    assert_eq!(sounds("+яблоня").join(" "), "j a1 b l o0 nj a0");
    assert_eq!(sounds("сч+астье").join(" "), "s ch a1 s tj j e0");
    assert_eq!((russian("chrome").as_str(), russian("USB").as_str(), russian("notepad").as_str()), ("хр+ом", "юэсби", "нотепад"));
    let Some(k) = kit() else { return };
    let dir = k.root.join(models::LIVE);
    if !dir.exists() { return eprintln!("пропущено: нет живого голоса") }
    let v = Live::open(&dir).unwrap();
    let mut bad = vec![];
    for (text, want) in [
        ("Старинный замок стоит на горе.", "з+амок"), ("Повесь замок на дверь сарая.", "зам+ок"), ("Сколько стоит билет до Москвы?", "ст+оит"), ("Машина стоит у подъезда.", "сто+ит"),
        ("Все готово, можно начинать.", "всё готово"), ("Все гости уже пришли.", "все г+ости"), ("Положи муки в тесто.", "мук+и"), ("Он испытал страшные муки.", "м+уки"),
        ("Еще три письма ждут ответа.", "ещё"), ("Я уже закрыла большую часть программ.", "б+ольшую"), ("Открываю большую таблицу.", "больш+ую"), ("Он еще спит.", "ещё спит"),
    ] {
        let m = v.marked(text);
        println!("{} {m}", if m.contains(want) { "ДА " } else { "НЕТ" });
        if !m.contains(want) { bad.push(format!("{m} — ждали {want}")) }
    }
    assert!(bad.len() <= 1, "{bad:#?}");
    for voice in kira_core::config::VOICES.iter().filter(|x| kira_core::config::alive(x.0)) {
        let s = Synth::new(&k.root, 1.0, voice.0).unwrap();
        for (text, words) in [("Привет! Открываю Chrome и Telegram, подождите минуту.", ["открываю", "минуту"]), ("Абракадабристый кракозябр ответил вежливо.", ["ответил", "вежливо"]), ("Кира, поставь wi-fi — он в списке «Сеть»…", ["поставь", "сеть"])] {
            let began = std::time::Instant::now();
            let (a, rate) = s.audio(text).unwrap();
            let long = a.len() as f64 / rate as f64;
            let t = k.rec.text(&resample(&a, rate, RATE)).to_lowercase();
            println!("{:7} {long:.1} с за {:.1} с: {t}", voice.1, began.elapsed().as_secs_f64());
            assert!((1.5..9.0).contains(&long) && words.iter().all(|w| t.contains(w)), "{}: {text} -> {t}", voice.1);
        }
    }
}

/// Словарь ударений: находится каждая строка, первая и последняя тоже, и почти все слова обычных ответов.
#[test]
fn every_word_of_the_dictionary_is_found() {
    use kira_core::live::lookup;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("d.txt");
    let mut words: Vec<String> = (0..1500u32).map(|i| format!("{}{}", ["а", "бег", "ёж", "квартиросъёмщик", "z"][i as usize % 5], "я".repeat((i % 7) as usize)) + &i.to_string()).collect();
    words.sort();
    std::fs::write(&file, words.iter().map(|w| format!("{w}\tзвук {w}\n")).collect::<String>()).unwrap();
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let got = lookup(&file, &refs).unwrap();
    for (w, g) in refs.iter().zip(&got) {
        assert_eq!(g.as_deref(), Some(format!("звук {w}").as_str()), "{w}");
    }
    assert!(lookup(&file, &["", "яяя", "0", "бе"]).unwrap().iter().all(Option::is_none));
    let Some(k) = kit() else { return };
    let real = k.root.join(models::LIVE).join("dictionary.txt");
    if !real.exists() { return }
    let common = "компьютер открой калькулятор громкость окно сделано сегодня минут нашла письмо программа документы готово закрываю папку файл браузер музыка завтра напоминание сообщение отправила температура рублей процентов видеокарта память диск экран ошибка интернет настройки голос микрофон извините пожалуйста хорошо сейчас конечно понедельник декабря января встреча совещание";
    let list: Vec<&str> = common.split(' ').collect();
    let lost: Vec<&str> = list.iter().zip(lookup(&real, &list).unwrap()).filter(|x| x.1.is_none()).map(|x| *x.0).collect();
    assert!(lost.is_empty(), "нет в словаре: {lost:?}");
}

/// Она говорит без пауз, а человек поверх просит остановиться: ждать конца её речи нельзя.
#[test]
fn stop_is_heard_in_the_middle_of_a_long_speech() {
    let Some(k) = kit() else { return };
    let long = "Сегодня в Москве облачно, днём до двух градусов тепла, ветер слабый, к вечеру обещают мокрый снег и гололёд на дорогах, поэтому лучше выйти из дома заранее и взять с собой зонт.";
    // Наушники или тихие колонки: микрофон почти не слышит её. Громкие колонки: слышит заметно.
    let (quiet, loud) = (say(&k.she, long, 0.02), say(&k.she, long, 0.12));
    let mut missed = vec![];
    for (hers, ask, voice) in [(&quiet, "Стоп!", &k.she), (&quiet, "Хватит.", &k.she), (&quiet, "Хватит.", &k.he), (&quiet, "Погоди.", &k.he), (&quiet, "Остановись.", &k.she), (&quiet, "Погоди, остановись.", &k.he), (&quiet, "Кира, погоди, остановись, не надо это искать.", &k.he), (&loud, "Погоди, остановись.", &k.he), (&loud, "Стой, подожди.", &k.she)] {
        let his = say(voice, ask, 0.45);
        let at = RATE * 3;
        let mut mixed = hers.clone();
        his.iter().enumerate().for_each(|(i, v)| if at + i < mixed.len() { mixed[at + i] += v });
        // Даём ровно до полутора секунд после последнего слова: она ещё говорит, тишины не было.
        let v = listen(k, &[(mixed[..(at + his.len() + RATE * 3 / 2).min(mixed.len())].to_vec(), true)]);
        if !v.iter().any(|x| x.0 == "text" && kira_core::instant::stop(&norm(&x.1))) {
            println!("«{ask}» не услышано посреди речи: {v:?}");
            missed.push(ask);
        }
    }
    // Синтезатор каждый раз говорит чуть иначе, и одно короткое «Хватит.» примерно в двух прогонах из десяти не разбирается.
    assert!(missed.iter().all(|a| *a == "Хватит.") && missed.len() <= 1, "не услышано: {missed:?}");
    let hers = loud;
    let v = listen(k, &[(hers, true)]);
    assert!(!v.iter().any(|x| x.0 == "text"), "остановила сама себя: {v:?}");
}


/// Английский: её голос разборчив, имя и просьба слышны, остановка поверх английской речи — тоже.
#[test]
fn english_is_spoken_and_understood() {
    let Some(k) = kit() else { return };
    if !k.root.join(models::TTS_EN).exists() {
        return eprintln!("пропущено: нет английского голоса");
    }
    for voice in ["heart", "george"] {
        let s = Synth::new(&k.root, 1.0, voice).unwrap();
        let t = k.rec.text(&say(&s, "There are eight planets in the solar system.", 0.5)).to_lowercase();
        assert!(t.contains("planets") && t.contains("solar system"), "{voice}: {t}");
        for text in ["Kira, open the calculator.", "Hey Kira, open the calculator."] {
            let v = listen(k, &[(still(0.5), false), (say(&s, text, 0.3), false), (still(1.2), false)]);
            let rest = v.iter().find_map(|x| strip_name(&x.1, "Кира"));
            assert_eq!(rest.as_deref().and_then(kira_core::en::to_ru).as_deref(), Some("открой калькулятор"), "{voice}, {text}: {v:?}");
        }
    }
}
