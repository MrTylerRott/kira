//! Сколько раз она остановит сама себя, если микрофон слышит её из колонок, и слышно ли при этом человека.
//! Запускается вручную: `./build.sh cargo test -p kira-core --release --test own_voice -- --ignored --nocapture`
use kira_core::instant::{self, halt_word};
use kira_core::ru::{norm, ratio};
use kira_core::speech::*;
use std::time::{Duration, Instant};

const ANSWERS: [&str; 6] = [
    "Небо кажется голубым из-за рассеяния света. Солнечный свет состоит из всех цветов радуги, просто мы видим их вместе как белый. Проходя через атмосферу, короткие синие волны рассеиваются намного сильнее, чем длинные красные. Поэтому синий свет приходит к нам со всех сторон, а не только прямо от Солнца. На закате свет проходит более длинный путь, почти весь синий успевает рассеяться, и остаются красные и оранжевые оттенки. Фиолетовый рассеивается ещё сильнее, но наши глаза хуже его различают, и часть его поглощает верхний слой атмосферы. На Луне атмосферы нет, поэтому там небо всегда чёрное, даже днём.",
    "Чтобы сварить хороший кофе дома, достаточно простых вещей. Возьмите свежие зёрна и смелите их прямо перед приготовлением. На одну чашку нужно около пятнадцати граммов кофе и двести пятьдесят миллилитров воды. Вода должна быть горячей, но не кипящей: примерно девяносто четыре градуса. Сначала смочите кофе небольшим количеством воды и подождите полминуты, пока выйдет газ. Затем медленно влейте остальное, стараясь лить по кругу. Весь процесс занимает около трёх минут. Если вкус слишком горький, сделайте помол крупнее, а если кислый, то мельче. Храните зёрна в закрытой банке, подальше от света и тепла.",
    "Ипотека и аренда отличаются не только размером платежа. При аренде вы платите за проживание и можете переехать в любой момент, просто предупредив хозяина за месяц. При ипотеке часть платежа идёт на погашение долга, и со временем квартира станет вашей. Но в первые годы почти весь платёж уходит на проценты. К этому добавляются страховка, налог и ремонт. Если вы планируете жить на одном месте меньше пяти лет, аренда часто получается выгоднее. Если дольше, стоит посчитать оба варианта. Полезно отложить запас на полгода платежей: это снизит риск при потере работы. И посмотрите, как менялись цены в вашем районе за последние годы.",
    "Вот что можно сделать, если ноутбук стал работать медленно. Сначала посмотрите, какие программы запускаются вместе с системой, и отключите лишние. Потом проверьте свободное место на диске: если его меньше десяти процентов, система начинает тормозить. Удалите старые загрузки и очистите корзину. Закройте вкладки браузера, которыми не пользуетесь: каждая занимает память. Проверьте температуру: если вентилятор постоянно шумит, возможно, внутри накопилась пыль. Иногда помогает простая перезагрузка, особенно если компьютер не выключали неделями. Если ничего не помогло, посмотрите, хватает ли оперативной памяти. Добавить её обычно дешевле, чем покупать новый ноутбук.",
    "Римская империя существовала несколько столетий, и причин её падения было много. Границы растянулись, и содержать армию становилось всё дороже. Императоры часто сменялись, иногда по нескольку за год. Деньги обесценивались, потому что в монетах оставалось всё меньше серебра. Торговля сокращалась, города пустели, а богатые землевладельцы перестали платить налоги. С севера и востока приходили новые народы, и часть из них селилась прямо на римских землях. В четыреста семьдесят шестом году последний западный император был свергнут. Восточная часть, которую мы называем Византией, простояла ещё почти тысячу лет. Историки до сих пор спорят, что было главным.",
    "Начать бегать проще, чем кажется, но не стоит торопиться. Первые две недели чередуйте бег и ходьбу: минуту бежите, две минуты идёте. Темп должен быть таким, чтобы вы могли спокойно говорить. Трёх тренировок в неделю вполне достаточно, между ними обязательно отдыхайте. Обувь лучше подобрать в специальном магазине, где посмотрят, как вы ставите стопу. Разминка перед бегом занимает пять минут и заметно снижает риск травм. Если появилась острая боль, прекратите тренировку и дайте ноге отдохнуть. Через два месяца большинство людей может пробежать пять километров без остановки. Записывайте тренировки: так виден прогресс, и это помогает не бросить.",
];
const WAYS: [&str; 6] = ["прежний", "сверка с тем, что звучит", "два раза подряд", "повтор без подсказок", "повтор по последним 1,4 с", "как в программе: два раза или без подсказок"];
/// Как её слышит микрофон ноутбука: тише, глуше, с отражениями и шумом комнаты.
fn room(x: &[f32], level: f32, seed: &mut u32) -> Vec<f32> {
    let mut out = vec![0.0; x.len()];
    for (d, g) in [(0, 1.0), (RATE * 13 / 1000, 0.5), (RATE * 37 / 1000, 0.35), (RATE * 71 / 1000, 0.2)] {
        for i in d..x.len() {
            out[i] += x[i - d] * g;
        }
    }
    let mut low = 0.0;
    for v in &mut out {
        low += 0.75 * (*v - low);
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *v = low * level + (*seed as f32 / u32::MAX as f32 - 0.5) * 0.004;
    }
    out
}

#[test]
#[ignore = "нужны модели речи и несколько минут"]
fn she_does_not_stop_herself() {
    let root = std::path::PathBuf::from(std::env::var("KIRA_SPEECH").unwrap());
    let rec = Recognizer::new(&root).unwrap();
    rec.expect("Кира");
    let man = Synth::new(&root, 1.0, "dmitri").unwrap();
    let asks: Vec<(String, Vec<f32>)> = ["Стоп!", "Хватит.", "Погоди.", "Остановись."].iter().map(|t| { let (a, r) = man.audio(t).unwrap(); let a = resample(&a, r, RATE); let top = a.iter().fold(0f32, |m, v| m.max(v.abs())); (t.to_string(), a.iter().map(|v| v / top * 0.45).collect()) }).collect();
    let mut seed = 7;
    // Ложных остановок, ответов с ложной остановкой, услышано просьб — для каждого способа.
    let (mut falsely, mut broken, mut heard, mut checks, mut asked, mut secs, mut answers) = ([0; WAYS.len()], [0; WAYS.len()], [0; WAYS.len()], 0, 0, 0.0, 0);
    let voices: Vec<&str> = ["maria", "f1", "f3", "dmitri"].into_iter().filter(|v| root.join(kira_core::models::voice_model(v)).exists()).collect();
    for voice in &voices {
        let she = Synth::new(&root, 1.1, voice).unwrap();
        for text in ANSWERS {
            let t0 = Instant::now();
            let (mut said, mut all) = (Said::default(), vec![0.0; 0]);
            for p in sentences(text) {
                let (a, r) = she.audio(&p).unwrap();
                let a = resample(&a, r, RATE);
                said.add(&p, t0 + Duration::from_secs_f64(all.len() as f64 / RATE as f64), a.len() as f64 / RATE as f64);
                all.extend(a);
                all.extend(vec![0.0; RATE / 5]);
            }
            let top = all.iter().fold(0f32, |m, v| m.max(v.abs()));
            all.iter_mut().for_each(|v| *v /= top);
            // Прежний способ помнил последние 600 знаков всего ответа.
            let whole: String = sentences(text).iter().map(|p| norm(p)).collect::<Vec<_>>().join(" ");
            let tail: String = whole.chars().skip(whole.chars().count().saturating_sub(600)).collect();
            let old = |w: &str| !tail.split_whitespace().any(|x| x == w || ratio(x, w) >= 0.75);
            let before = std::cell::Cell::new(false);
            let hits = |a: &[f32], end: usize| {
                let top = a.iter().fold(1e-4f32, |m, v| m.max(v.abs()));
                let a: Vec<f32> = a.iter().map(|v| if v.abs() < top * 0.06 { 0.0 } else { v / top * 0.3 }).collect();
                let h = norm(&rec.text_with(&a, &instant::HALT_HINTS));
                let near = said.words(t0 + Duration::from_secs_f64(end as f64 / RATE as f64), 2.0);
                let new = |h: &str| h.split_whitespace().any(|w| halt_word(w) && !hers(w, &near));
                let now = new(&h);
                let twice = now && before.get();
                let plain = now && new(&norm(&rec.text(&a)));
                // Решение — то же, что в программе, а не его повтор здесь.
                let mut maybe = before.get();
                let real = halts(now, &mut maybe, || plain);
                before.set(maybe);
                let late = now && new(&norm(&rec.text_with(&a[RATE * 6 / 10..], &instant::HALT_HINTS)));
                ([h.split_whitespace().any(|w| halt_word(w) && old(w)), now, twice, plain, late, real], h, near)
            };
            for level in [0.12, 0.3] {
                let mic = room(&all, level, &mut seed);
                before.set(false);
                let mut bad = [false; WAYS.len()];
                for end in (RATE * 2..mic.len()).step_by(RATE / 2) {
                    let (r, h, near) = hits(&mic[end - RATE * 2..end], end);
                    checks += 1;
                    for k in 0..WAYS.len() { falsely[k] += r[k] as usize; bad[k] |= r[k]; }
                    if r[0] || r[1] { println!("{voice} {level} {:.1} с: {r:?} слышно «{h}», звучало «{near}»", end as f64 / RATE as f64) }
                }
                for k in 0..WAYS.len() { broken[k] += bad[k] as usize; }
                answers += 1;
                secs += mic.len() as f64 / RATE as f64;
                // Человек просит остановиться посреди ответа: слушаем полторы секунды после его слов.
                for (i, (ask, his)) in asks.iter().enumerate() {
                    let at = mic.len() * (i + 1) / 6;
                    let mut m = mic.clone();
                    his.iter().enumerate().for_each(|(j, v)| if at + j < m.len() { m[at + j] += v });
                    before.set(false);
                    let mut got = [false; WAYS.len()];
                    for end in (at + RATE / 2..at + his.len() + RATE * 3 / 2).step_by(RATE / 2) {
                        let r = hits(&m[end - RATE * 2..end], end).0;
                        for k in 0..WAYS.len() { got[k] |= r[k]; }
                    }
                    asked += 1;
                    for k in 0..WAYS.len() { heard[k] += got[k] as usize; }
                    if got.contains(&false) { println!("{voice} {level} «{ask}»: {got:?}") }
                }
            }
        }
    }
    println!("ответов {answers}, секунд {secs:.0}, проверок {checks}, просьб {asked}");
    for (k, way) in WAYS.iter().enumerate() { println!("{way}: ложных {}, оборвано ответов {}, просьбу услышала {}", falsely[k], broken[k], heard[k]) }
    // Последний способ — `halts`, как в программе.
    let k = WAYS.len() - 1;
    assert_eq!(broken[k], 0, "она остановила сама себя");
    assert!(heard[k] >= heard[0], "просьбу человека слышно хуже, чем раньше");
}
