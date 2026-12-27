//! Просьбы о защите подключений голосом и текстом. Разбираются здесь же, без модели: остановить облако можно и тогда, когда оно недоступно.

use super::LANDS;
use crate::extras::store::stems;
use crate::ru::{is, norm};
use crate::rx;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Turn(bool),
    Status,
    Check,
    Country,
    Ip,
    Connected,
    Protected,
    /// защищать только эти; нейросети — по названию бренда
    Only(Vec<&'static str>),
    Protect(Vec<&'static str>, bool),
    /// добавить страны или убрать
    Countries(Vec<String>, bool),
    /// «добавь ещё одну страну», а какую — не сказано
    Which,
    List,
    /// аварийная остановка всего облачного или её снятие
    Pause(bool),
    /// приостановить саму защиту на столько минут; 0 — вернуть
    Nap(u32),
    /// проверить, как срабатывает защита
    Test,
    Vpn,
    /// готовый профиль
    Profile(&'static str),
    PauseOne(&'static str, bool),
    Local(bool),
    Activity,
    Sent(Option<&'static str>, Span),
    Given(Option<&'static str>),
    Why(Option<&'static str>),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Span {
    Today,
    Week,
    Month,
}

/// Как называют нейросети на слух.
const NAMES: [(&str, &str); 11] = [
    ("claude", r"claude|клод\w{0,2}|клауд\w{0,2}|клоуд\w{0,2}|anthropic|антропик\w{0,2}|антроп[иэ]к"),
    ("openai", r"open ?ai|опен ?(?:эй ?ай|аи|ай|ai|ией)|chat ?gpt|чат ?(?:гпт|джи ?пи ?ти|жпт|gpt)|gpt|гпт|джипити"),
    ("gemini", r"gemini|дж[еэ]мин[иа]й?|гемини"),
    ("groq", r"groq"),
    ("deepseek", r"deep ?seek|дип ?сик\w{0,2}"),
    ("openrouter", r"open ?router|опен ?роутер\w{0,2}"),
    ("mistral", r"mistral|мистрал\w{0,2}"),
    ("xai", r"x ?ai|grok|грок\w{0,2}"),
    ("zai", r"z ?\.?ai|glm|глм|зет ?ай"),
    ("own", r"сво\w+ сервер\w{0,2}|my (?:own )?server"),
    ("", r"$^"),
];
fn brands(s: &str) -> Vec<&'static str> {
    static RE: LazyLock<Vec<(&str, fancy_regex::Regex)>> = LazyLock::new(|| NAMES.iter().filter(|n| !n.0.is_empty()).map(|n| (n.0, fancy_regex::Regex::new(&format!(r"(?<!\w)(?:{})(?!\w)", n.1)).expect("названия"))).collect());
    let mut found: Vec<(usize, &'static str)> = RE.iter().filter_map(|(b, r)| r.find(s).ok().flatten().map(|m| (m.start(), *b))).collect();
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

/// Обиходные названия, которых нет в таблице стран.
const ALSO: [(&str, &str); 20] = [("южная корея", "KR"), ("северная корея", "KP"), ("south korea", "KR"), ("north korea", "KP"), ("америка", "US"), ("сша", "US"), ("штаты", "US"), ("usa", "US"), ("america", "US"), ("англия", "GB"), ("британия", "GB"), ("england", "GB"), ("uk", "GB"), ("эмираты", "AE"), ("оаэ", "AE"), ("корея", "KR"), ("белоруссия", "BY"), ("голландия", "NL"), ("киргизия", "KG"), ("молдавия", "MD")];
/// Страны, названные в просьбе, в любом падеже, по порядку.
pub fn lands(text: &str) -> Vec<String> {
    static ALL: LazyLock<Vec<(Vec<String>, String)>> = LazyLock::new(|| {
        let mut v: Vec<(Vec<String>, String)> = LANDS.iter().flat_map(|l| [(l.1.to_lowercase(), l.0.clone()), (l.2.to_lowercase(), l.0.clone())]).chain(ALSO.iter().map(|a| (a.0.to_string(), a.1.to_string())))
            // «Корея», но «Корею»: у таких слов основа в винительном падеже другая.
            .flat_map(|(n, c)| [(stems(&n.replace("ея", "ею")), c.clone()), (stems(&n), c)]).filter(|x| !x.0.is_empty()).collect();
        // Длинные раньше: «Южная Корея» — не «Корея», «Гвинея-Бисау» — не «Гвинея».
        v.sort_by_key(|x| std::cmp::Reverse((x.0.len(), x.0.iter().map(String::len).sum::<usize>())));
        v
    });
    let words = stems(text);
    let mut used = vec![false; words.len()];
    let mut out: Vec<(usize, String)> = vec![];
    for (w, code) in ALL.iter() {
        // «Того» — ещё и обычное слово.
        if code == "TG" && !norm(text).contains("тоголез") && !norm(text).contains("togo") {
            continue;
        }
        // У Нигера и Нигерии основа одна: различает их только окончание.
        let low = norm(text);
        if (code == "NE" && low.contains("нигери")) || (code == "NG" && !low.contains("нигери") && !low.contains("nigeria")) {
            continue;
        }
        for at in 0..(words.len() + 1).saturating_sub(w.len()) {
            if words[at..at + w.len()] == w[..] && !used[at..at + w.len()].contains(&true) {
                used[at..at + w.len()].fill(true);
                out.push((at, code.clone()));
            }
        }
    }
    out.sort();
    let mut seen = vec![];
    out.into_iter().map(|x| x.1).filter(|c| !seen.contains(c) && { seen.push(c.clone()); true }).collect()
}

/// Без этих кусочков просьба точно не о защите: обычные команды дальше первой строки не идут и ничего не ждут.
const ABOUT: [&str; 40] = ["защит", "щит", "подключ", "соедин", "облачн", "облак", "нейросет", "стран", "локальн", "трафик", "данны", "сведени", "айпи", "ай пи", "ip", "адрес", "активност", "монитор", "запрос", "доступ", "обращени", "почему", "отчего", "остановк", "отправля", "передаё", "передае", "уходит", "guard", "protect", "cloud", "connection", "requests", "network", "countr", "local", "offline", "data", "vpn", "впн"];
const ALSO_ABOUT: [&str; 8] = ["traffic", "access", "emergency", "why ", "профил", "profile", "мегабайт", "информаци"];
/// О чём просят. None — не о защите.
pub fn parse(text: &str) -> Option<Say> {
    let low = text.to_lowercase();
    if !ABOUT.iter().chain(&ALSO_ABOUT).any(|w| low.contains(w)) {
        return None;
    }
    let s = crate::window::bare(text);
    let s = rx!(r"^(?:(?:please|can you|could you|hey|kira|now)\s+)+|\s+please$").replace_all(&s, "").into_owned();
    let who = brands(&s);
    let one = who.first().copied();
    const SHIELD: &str = r"(?:защит\w+(?: (?:подключени\w+|соединени\w+|нейросет\w+|сети))?|(?:ai )?connection guard|(?:the )?(?:connection |network )?(?:guard|protection)|щит)";
    let re = |p: &str| is(&crate::ru::made(&p.replace("{S}", SHIELD)), &s);
    const NETS: &str = r"(?:облачн\w+(?: (?:запрос\w*|нейросет\w+|модел\w+|подключени\w+))?|(?:запрос\w*|подключени\w+|обращени\w+) (?:к|в) (?:облак\w+|нейросет\w+|облачн\w+ \w+))";
    let net = |p: &str| is(&crate::ru::made(&p.replace("{N}", NETS)), &s);

    // -- остановить и возобновить: раньше всего остального
    if is(rx!(r"^(?:(?:включи|нажми|сделай|активируй) )?(?:аварийн|экстренн)\w+ остановк\w$|^(?:activate |do |press )?(?:the )?emergency stop$"), &s) {
        return Some(Say::Pause(true));
    }
    if is(rx!(r"^(?:сними|отмени|выключи|убери) (?:аварийн|экстренн)\w+ остановк\w$|^(?:release|cancel|clear)(?: the)? emergency stop$"), &s) {
        return Some(Say::Pause(false));
    }
    if let Some(m) = crate::ru::caps(rx!(r"^(?:приостанови|отключи|выключи|pause|disable) (?:защит\w+(?: подключени\w+)?|(?:the )?(?:connection )?(?:protection|guard)) (?:на|for) (?:(\d{1,4}) )?(минут\w*|час\w*|minutes?|(?:an )?hours?|полчаса|half an hour)$"), &s) {
        let n: u32 = m.get(1).and_then(|n| n.as_str().parse().ok()).unwrap_or(1);
        let unit = &m[2];
        return Some(Say::Nap(if unit.starts_with("пол") || unit.starts_with("half") { 30 } else if unit.starts_with("час") || unit.contains("hour") { n * 60 } else { n }.clamp(1, 1440)));
    }
    if is(rx!(r"^(?:верни|возобнови) защит\w+(?: подключени\w+)?$|^(?:resume|restore)(?: the)? (?:connection )?protection$"), &s) {
        return Some(Say::Nap(0));
    }
    if is(rx!(r"^(?:проверь|протестируй|испытай)(?:,)? (?:как работает )?(?:работу )?защит\w+(?: подключени\w+)?$|^(?:test|check)(?: the)? (?:connection )?(?:protection|guard)$"), &s) {
        return Some(Say::Test);
    }
    if is(rx!(r"^(?:какой у меня |какой )?(?:статус |состояние )?(?:vpn|впн)(?: (?:включен|работает|подключен|активен))?$|^(?:включен|работает|подключен|активен)(?: ли)?(?: у меня)?(?: сейчас)? (?:vpn|впн)$|^is (?:the |my )?vpn (?:on|connected|working|active)$|^vpn status$"), &s) {
        return Some(Say::Vpn);
    }
    if is(rx!(r"^(?:включи|поставь|выбери|переключи на|use|choose|switch to|turn on)(?: the)? .*(?:профил\w+|profile)|^(?:включи|поставь) (?:строг\w+|стандартн\w+) защит\w+(?: подключени\w+)?$"), &s) && (is(rx!(r"защит|protection|guard|профил|profile"), &s)) {
        for (w, id) in [("строг", "strict"), ("strict", "strict"), ("стандартн", "standard"), ("обычн", "standard"), ("standard", "standard"), ("vpn", "vpn"), ("впн", "vpn"), ("доверен", "trusted"), ("trusted", "trusted")] {
            if s.contains(w) { return Some(Say::Profile(id)) }
        }
    }
    if net(r"^(?:(?:срочно|немедленно|сейчас же) )?(?:останови|прекрати|заблокируй|запрети|отключи|выключи|приостанови|оборви)(?: (?:сейчас|немедленно|срочно))?(?: все)? {N}$") || is(rx!(r"^(?:stop|pause|block|kill)(?: all)?(?: the)? cloud(?: (?:requests|traffic|ai|models|connections))?$"), &s) {
        return Some(Say::Pause(true));
    }
    if net(r"^(?:возобнови|разреши|верни|включи|восстанови|продолжи)(?: снова| обратно)?(?: все)? {N}$") || is(rx!(r"^(?:возобнови|восстанови|верни)(?: все)? (?:подключени\w+|соединени\w+)$|^(?:resume|allow|restore)(?: all)?(?: the)? (?:cloud(?: (?:requests|traffic|ai|models|connections))?|connections)$"), &s) {
        return Some(Say::Pause(false));
    }
    if let Some(b) = one.filter(|_| who.len() == 1) {
        if is(rx!(r"^(?:останови|прекрати|приостанови|заблокируй|запрети|отключи)(?: все)? (?:(?:подключени\w+|запрос\w*|обращени\w+|доступ|соединени\w+)(?: (?:к|в|с))? )(?!.*защит)|^(?:stop|pause|block) (?:the )?(?:connection|requests|access) (?:to|with) "), &s) {
            return Some(Say::PauseOne(b, true));
        }
        if is(rx!(r"^(?:возобнови|восстанови|разреши|верни)(?: все)? (?:(?:подключени\w+|запрос\w*|обращени\w+|доступ|соединени\w+)(?: (?:к|в|с))? )|^(?:resume|allow|restore) (?:the )?(?:connection|requests|access) (?:to|with) "), &s) {
            return Some(Say::PauseOne(b, false));
        }
    }
    // -- локальный режим
    if is(rx!(r"^(?:перейди|переключись|переходи|включи|активируй)(?: (?:в|на))?(?: полностью)? локальн\w+ режим$|^работай только (?:на компьютере|локально)$|^(?:switch to|turn on|enable|go to|go)(?: the)? (?:local(?: only)?|offline)(?: mode)?$"), &s) {
        return Some(Say::Local(true));
    }
    if is(rx!(r"^(?:выключи|отключи|выйди из|заверши)(?: полностью)? локальн\w+ режим\w?$|^(?:turn off|disable|leave|exit)(?: the)? local(?: only)?(?: mode)?$"), &s) {
        return Some(Say::Local(false));
    }
    // -- страны
    if who.is_empty() {
        let add = is(rx!(r"^(?:добавь|добавить|внеси|включи|впиши|поставь|add|block)(?: |$)"), &s);
        let del = is(rx!(r"^(?:убери|удали|исключи|вычеркни|сними|remove|delete)(?: |$)"), &s);
        // Одного слова «список» мало: списки бывают покупок, дел и путешествий.
        let other = is(rx!(r"заметк|таблиц|документ|путешеств|отпуск|покуп|жела|travel|trip|note|document|vacation|wish|shopping"), &s);
        let ours = !other && is(rx!(r"(?:список|спис\w+) (?:\w+ )?(?:стран\w*|защит\w+)(?: |$)|(?:ограниченн|запрещенн|заблокированн|разрешенн)\w+ стран|(?:в|из) защит\w+(?: подключени\w+)?(?: |$)|(?:list of|blocked|restricted|allowed) (?:\w+ )?countries|countries list|(?:to|from) (?:the )?(?:connection )?(?:guard|protection)(?: |$)"), &s);
        if (add || del) && (ours || is(rx!(r"^(?:добавь|убери|удали|исключи|add|remove|block)(?: еще)?(?: одну| the)? (?:страну|страны|country|countries)(?: \w+){0,4}$"), &s)) {
            let l = lands(&s);
            if !l.is_empty() {
                return Some(Say::Countries(l, add));
            }
            if ours && is(rx!(r"страну|country"), &s) || is(rx!(r"^(?:добавь|add)(?: еще)?(?: одну| a| another)? (?:страну|country)$"), &s) {
                return Some(Say::Which);
            }
        }
        if is(rx!(r"^(?:какие|покажи|перечисли|назови)(?: сейчас| мне| у меня)* (?:стран\w+(?: (?:сейчас|у меня|в списке|в защите|выбран\w*|ограничен\w*|запрещен\w*|указан\w*))+|(?:выбранн\w+|ограниченн\w+|запрещенн\w+) стран\w+|список (?:ограниченн\w+ |запрещенн\w+ )?стран)$|^(?:which|what|list|show)(?: the)? (?:selected |blocked |restricted )?countries(?: are)?(?: (?:selected|blocked|restricted|in the list|now))*$"), &s) {
            return Some(Say::List);
        }
    }
    // -- кого защищать
    if !who.is_empty() {
        if is(rx!(r"^(?:защити|защищай|оставь защиту|включи защиту)(?: для)? только |^(?:protect|guard) only |^only protect "), &s) {
            return Some(Say::Only(who));
        }
        if is(rx!(r"^(?:защити|защищай|включи защиту(?: подключени\w+)?(?: для| к)?|добавь защиту(?: для)?|поставь защиту(?: на| для)?) |^(?:protect|guard|enable protection for|turn on protection for) "), &s) {
            return Some(Say::Protect(who, true));
        }
        if is(rx!(r"^(?:не защищай|сними защиту(?: с| для)?|(?:выключи|отключи|убери) защиту(?: подключени\w+)?(?: для| с| к| у)?) |^(?:(?:do not|don't|stop) (?:protect|guard)(?:ing)?|(?:disable|turn off|remove) protection (?:for|from)) "), &s) {
            return Some(Say::Protect(who, false));
        }
    }
    // -- включить, выключить, спросить
    if re(r"^(?:включи|активируй|запусти|поставь|turn on|enable|activate) {S}$") {
        return Some(Say::Turn(true));
    }
    if re(r"^(?:выключи|отключи|убери|сними|turn off|disable) {S}$") {
        return Some(Say::Turn(false));
    }
    if re(r"^(?:какой |каков |какое |скажи |покажи |what is |what's |show )?(?:сейчас )?(?:the )?(?:статус|состояние|status(?: of)?) {S}$|^{S} (?:включен\w?|работает|активн\w+|status|on|working)$|^(?:работает ли|включена ли|активна ли|is) {S}(?: (?:сейчас|on|working|enabled|active))?$|^что с защитой(?: подключени\w+)?$") {
        return Some(Say::Status);
    }
    if is(rx!(r"^(?:проверь|перепроверь) (?:мое |мои |интернет |сетевое )?(?:подключени\w|соединени\w)(?: к (?:интернету|сети|нейросет\w+))?$|^check (?:my |the )?(?:connection|network)$"), &s) {
        return Some(Say::Check);
    }
    if is(rx!(r"^(?:какая|определи|покажи|скажи|из какой|в какой|назови)(?: у меня| мне| сейчас| моя| мою)* стран\w(?: (?:сейчас|у меня|моего|подключени\w|моего подключени\w))*$|^(?:страна подключения)$|^(?:what|which)(?: is|'s)?(?: my| the)?(?: connection| current)? country(?: (?:am i in|is my connection|now|connection))*$|^what(?: is|'s) (?:my|the) connection country$"), &s) {
        return Some(Say::Country);
    }
    if is(rx!(r"^(?:покажи|скажи|какой|назови)(?: мне| у меня| сейчас)* (?:мой |публичный |внешний )*(?:ip|ай ?пи|айпи)(?:[ -]?адрес)?(?: (?:сейчас|у меня))*$|^(?:show|what(?: is|'s)|tell me) my (?:public )?ip(?: address)?$"), &s) {
        return Some(Say::Ip);
    }
    if is(rx!(r"^(?:какие|перечисли|покажи|назови)(?: сейчас| мне| у меня| облачные)* нейросети(?: (?:сейчас|у меня|под|уже))* (?:защищен\w*|защищаются|под защитой|защитой)(?: сейчас)?$|^(?:какие|перечисли|покажи)(?: сейчас)? защищен\w+ нейросети$|^(?:which|what) (?:ais?|models|connections|networks) are (?:now )?protected(?: now)?$"), &s) {
        return Some(Say::Protected);
    }
    if is(rx!(r"^(?:какие|перечисли)(?: сейчас| облачные)* нейросети(?: (?:сейчас|у меня|к тебе))* подключен\w*(?: сейчас)?$|^(?:which|what) (?:ais?|models|networks) are (?:now )?connected(?: now)?$"), &s) {
        return Some(Say::Connected);
    }
    if is(rx!(r"^(?:покажи|открой)(?: мне)? (?:(?:сетевую|интернет) активность(?: нейросетей)?|монитор сети|сетевой монитор)$|^(?:show|open)(?: me)?(?: the)? network (?:activity|monitor)$"), &s) {
        return Some(Say::Activity);
    }
    if is(rx!(r"^сколько(?: всего)? (?:данных|трафика|мегабайт|информации)(?: (?:сегодня|за|сейчас|эту|этот|последн\w+|неделю|месяц|было|уже|мы|ты|я))* (?:отправ\w+|ушло|передан\w*|потрачен\w*|отослан\w*)|^how much (?:data|traffic) (?:was |have (?:i|you|we) |has been |did (?:i|you|we) )?(?:sent|send)"), &s) {
        let span = if is(rx!(r"недел|week"), &s) { Span::Week } else if is(rx!(r"месяц|month"), &s) { Span::Month } else { Span::Today };
        return Some(Say::Sent(one, span));
    }
    if is(rx!(r"^(?:какие|что за) (?:данные|сведения)(?: обо мне| сейчас| мои)* (?:отправляются|уходят|передаются|ты (?:отправляешь|передаешь)|видит|получает)|^что (?:ты )?(?:отправляешь|передаешь|уходит|отправляется|передается|знает обо мне)(?: (?:в|к|во))? (?=\S)(?!.*(?:файл|почт|письм))|^what data (?:is|are|do you|goes|gets)(?: being)?(?: sent| send| shared| share)?(?: (?:to|with))?"), &s) && (one.is_some() || is(rx!(r"нейросет|облак|cloud|\bai\b"), &s)) {
        return Some(Say::Given(one));
    }
    if is(rx!(r"^(?:почему|отчего)(?: сейчас)? .*(?:недоступ\w+|не работает|не отвечает|приостановлен\w*|остановлен\w*|заблокирован\w*|отключен\w*)|^why is .*(?:unavailable|not working|paused|blocked|stopped)|^why (?:doesn't|isn't) .*(?:work|working|available|respond)"), &s) && (one.is_some() || is(rx!(r"нейросет|облак|cloud"), &s)) {
        return Some(Say::Why(one));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_example_of_the_request() {
        use Say::*;
        let c = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        for (t, want) in [
            ("включи защиту подключений", Turn(true)),
            ("Какой статус защиты?", Status),
            ("проверь подключение", Check),
            ("какая сейчас страна подключения?", Country),
            ("покажи мой IP", Ip),
            ("Какие нейросети сейчас подключены?", Connected),
            ("какие нейросети сейчас защищены", Protected),
            ("защити только Claude", Only(vec!["claude"])),
            ("Включи защиту для Claude и OpenAI.", Protect(vec!["claude", "openai"], true)),
            ("добавь Россию в список ограниченных стран", Countries(c(&["RU"]), true)),
            ("добавь ещё одну страну в список защиты", Which),
            ("какие страны сейчас выбраны?", List),
            ("останови все облачные запросы", Pause(true)),
            ("останови подключение к Claude", PauseOne("claude", true)),
            ("перейди в локальный режим", Local(true)),
            ("покажи сетевую активность", Activity),
            ("сколько данных сегодня отправлено в OpenAI?", Sent(Some("openai"), Span::Today)),
            ("какие данные отправляются в Claude?", Given(Some("claude"))),
            ("почему Claude сейчас недоступен?", Why(Some("claude"))),
            ("аварийная остановка", Pause(true)),
            ("emergency stop", Pause(true)),
            ("приостанови защиту на 15 минут", Nap(15)),
            ("отключи защиту подключений на час", Nap(60)),
            ("pause protection for 2 hours", Nap(120)),
            ("верни защиту", Nap(0)),
            ("проверь защиту", Test),
            ("test the protection", Test),
            ("работает ли VPN?", Vpn),
            ("включи строгую защиту", Profile("strict")),
            ("поставь профиль защиты vpn", Profile("vpn")),
            // то же своими словами
            ("выключи защиту", Turn(false)),
            ("отключи защиту для чат гпт", Protect(vec!["openai"], false)),
            ("убери Китай и Южную Корею из списка стран", Countries(c(&["CN", "KR"]), false)),
            ("добавь в список стран Китай, Иран и США", Countries(c(&["CN", "IR", "US"]), true)),
            ("останови облачные нейросети", Pause(true)),
            ("возобнови подключения", Pause(false)),
            ("разреши доступ к клоду", PauseOne("claude", false)),
            ("выключи локальный режим", Local(false)),
            ("turn on connection guard", Turn(true)),
            ("add China to the list of countries", Countries(c(&["CN"]), true)),
            ("stop all cloud requests", Pause(true)),
            ("protect only Claude", Only(vec!["claude"])),
            ("why is Claude not working", Why(Some("claude"))),
            ("switch to local mode", Local(true)),
            ("what is my IP address", Ip),
        ] {
            assert_eq!(parse(t), Some(want), "{t}");
        }
    }
    #[test]
    fn other_requests_are_left_alone() {
        for t in [
            "останови музыку", "останови загрузку", "проверь почту", "открой Claude", "переключись на Claude", "какая погода в Германии", "включи облачный рендеринг", "добавь Россию в чемпионы", "покажи карту России", "какая страна самая большая",
            "сколько данных помещается на диск", "почему не работает принтер", "что ты умеешь", "добавь молоко в список покупок", "открой защитник Windows", "какие модели есть", "расскажи про защиту информации", "почему небо голубое", "покажи страну на карте", "отправь Клоду письмо", "open cloud storage", "stop the music", "what is the capital of China",
        ] {
            assert_eq!(parse(t), None, "{t}");
        }
    }
    #[test]
    fn countries_in_any_case() {
        assert_eq!(lands("Германию, Казахстан и Соединённые Штаты"), ["DE", "KZ", "US"]);
        assert_eq!(lands("Северная Корея и Гвинея-Бисау"), ["KP", "GW"]);
        assert_eq!(lands("Нигерию и Гвинею"), ["NG", "GN"]);
        assert_eq!(lands("Нигер"), ["NE"]);
        assert!(lands("ничего из того что было").is_empty());
    }
}
