//! Команда, которая только смотрит: строгий разбор вместо поиска опасных слов.
//!
//! Текст на экране мог подсказать модели что угодно, поэтому без вопроса проходит лишь то, что целиком собрано из
//! перечисленного здесь: известные команды, известные ключи, простые выражения над `$_`. Всё непонятное — не просмотр.
//! Чтения файлов, буфера обмена, паролей и чужих командных строк здесь нет: вывод уходит модели.

use crate::ru::{caps, is};
use crate::rx;

/// С чего команда может начинаться.
const SOURCES: [&str; 48] = [
    "get-process", "get-service", "get-date", "get-psdrive", "get-volume", "get-disk", "get-partition", "get-physicaldisk", "get-storagereliabilitycounter", "get-netadapter", "get-netipaddress", "get-netipconfiguration",
    "get-netconnectionprofile", "get-netfirewallprofile", "get-nettcpconnection", "get-dnsclientserveraddress", "get-mpcomputerstatus", "get-computerinfo", "get-hotfix", "get-printer", "get-printjob", "get-appxpackage",
    "get-startapps", "get-package", "get-scheduledtask", "get-culture", "get-uiculture", "get-timezone", "get-uptime", "get-pnpdevice", "get-localuser", "get-ciminstance", "get-wmiobject", "get-counter", "get-childitem",
    "get-item", "get-itemproperty", "get-winuserlanguagelist", "get-smbshare", "get-location", "test-path", "gci", "dir", "gps", "ps", "gsv", "gcim", "gwmi",
];
/// У этих среди свойств есть чужие командные строки: свойства только по именам, без «*».
const CLOSED: [&str; 8] = ["get-process", "gps", "ps", "get-ciminstance", "gcim", "get-wmiobject", "gwmi", "get-scheduledtask"];
const CIM: [&str; 4] = ["get-ciminstance", "gcim", "get-wmiobject", "gwmi"];
/// О чём можно спросить через Get-CimInstance. Перечень, а не запреты: Win32_PingStatus, например, сам ходит в сеть.
const CLASSES: [&str; 41] = [
    "win32_operatingsystem", "win32_computersystem", "win32_computersystemproduct", "win32_processor", "win32_battery", "win32_bios", "win32_baseboard", "win32_physicalmemory", "win32_physicalmemoryarray", "win32_logicaldisk", "win32_diskdrive", "win32_diskpartition",
    "win32_volume", "win32_videocontroller", "win32_desktopmonitor", "win32_networkadapter", "win32_networkadapterconfiguration", "win32_printer", "win32_sounddevice", "win32_usbcontroller", "win32_pnpentity", "win32_timezone", "win32_quickfixengineering",
    "win32_useraccount", "win32_pagefileusage", "win32_systemenclosure", "win32_shadowcopy", "win32_localtime", "win32_startupcommand", "win32_perfformatteddata_perfos_processor", "win32_perfformatteddata_perfos_memory", "win32_perfformatteddata_perfproc_process",
    "win32_perfformatteddata_perfdisk_logicaldisk", "win32_temperatureprobe", "win32_fan", "antivirusproduct", "firewallproduct", "wmimonitorbrightness", "msacpi_thermalzonetemperature", "win32_process", "win32_service",
];
/// Что может стоять после «|».
const FILTERS: [&str; 18] = ["select-object", "select", "sort-object", "sort", "where-object", "where", "?", "foreach-object", "%", "measure-object", "measure", "group-object", "format-table", "ft", "format-list", "fl", "out-string", "out-null"];
/// Ключи — только целиком: сокращения вроде «-Comp» PowerShell понимает сам, а мы нет. Привычные «-desc» и «-expand» названы.
const KEYS: [&str; 54] = [
    "first", "last", "skip", "unique", "property", "expandproperty", "excludeproperty", "descending", "sum", "average", "maximum", "minimum", "line", "name", "displayname", "id", "path", "literalpath", "recurse", "file", "directory",
    "hidden", "force", "depth", "filter", "include", "exclude", "erroraction", "ea", "classname", "class", "namespace", "driveletter", "status", "state", "autosize", "wrap", "width", "addressfamily", "interfacealias", "physical",
    "listen", "localport", "format", "uformat", "allusers", "printername", "psprovider", "filesystem", "presentonly", "process", "counter", "desc", "expand",
];
const COMPARE: [&str; 17] = ["eq", "ne", "gt", "lt", "ge", "le", "like", "notlike", "match", "notmatch", "contains", "notcontains", "in", "notin", "and", "or", "f"];

/// Остаток текста; было ли уже чтение из [`CLOSED`]; остались ли неназванными свойства процессов и служб:
/// сами по себе они могут показать и командную строку.
struct Reader<'a>(&'a str, bool, bool);

/// Откуда слово: от этого зависит, что в нём можно.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Source,
    Cim,
    Counter,
    Test,
    Field,
}

impl Reader<'_> {
    fn gap(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t']);
    }
    fn eat(&mut self, s: &str) -> bool {
        self.gap();
        let ok = self.0.starts_with(s);
        if ok {
            self.0 = &self.0[s.len()..];
        }
        ok
    }
    /// Кусок по выражению с начала строки; выражение обязано начинаться с «^».
    fn take(&mut self, r: &fancy_regex::Regex) -> Option<String> {
        self.gap();
        let n = caps(r, self.0)?[0].len();
        let out = self.0[..n].to_string();
        self.0 = &self.0[n..];
        (n > 0).then_some(out)
    }

    fn script(&mut self) -> Option<()> {
        loop {
            self.pipeline(0)?;
            if std::mem::take(&mut self.2) {
                return None;
            }
            self.gap();
            if self.0.is_empty() {
                return Some(());
            }
            if !(self.eat(";") || self.eat("\r\n") || self.eat("\n")) {
                return None;
            }
            // Точка с запятой в самом конце.
            if self.0.trim().is_empty() {
                return Some(());
            }
        }
    }
    fn pipeline(&mut self, deep: usize) -> Option<()> {
        if self.eat("(") {
            self.inside(deep)?;
            // Разность дат: (Get-Date) - (Get-CimInstance …).LastBootUpTime
            while self.take(rx!(r"^[*/+-](?=\s*[(\d])")).is_some() {
                if self.eat("(") { self.inside(deep)? } else { self.take(rx!(r"(?i)^\d+(?:\.\d+)?(?:[kmgtp]b)?(?![\w.])")).map(drop)? }
            }
        } else {
            self.command(&SOURCES)?;
        }
        while self.eat("|") {
            self.command(&FILTERS)?;
        }
        Some(())
    }
    /// Скобка уже открыта: команда, закрывающая скобка и свойства результата — (Get-Process).Count, но не вызов.
    fn inside(&mut self, deep: usize) -> Option<()> {
        if deep > 5 {
            return None;
        }
        self.pipeline(deep + 1)?;
        if !self.eat(")") {
            return None;
        }
        while self.0.starts_with('.') {
            if private(&self.take(rx!(r"^\.[A-Za-z]\w*(?![\w(])"))?) {
                return None;
            }
            self.2 = false; // названо одно свойство
        }
        Some(())
    }
    fn command(&mut self, known: &[&str]) -> Option<()> {
        let name = self.take(rx!(r"^(?:[A-Za-z]+(?:-[A-Za-z]+)?(?![\w.\\/:-])|\?(?=[\s{])|%(?=[\s{]))"))?.to_lowercase();
        if !known.contains(&name.as_str()) {
            return None;
        }
        // Блоки со свойствами понимают только эти команды; остальным они ни к чему.
        let blocks = ["select-object", "select", "sort-object", "sort", "where-object", "where", "?", "foreach-object", "%", "group-object", "measure-object", "measure", "format-table", "ft", "format-list", "fl"].contains(&name.as_str());
        let each = ["foreach-object", "%"].contains(&name.as_str());
        let test = ["where-object", "where", "?"].contains(&name.as_str());
        let place = match name.as_str() {
            "get-counter" => Place::Counter,
            n if CIM.contains(&n) => Place::Cim,
            n if SOURCES.contains(&n) => Place::Source,
            _ if test => Place::Test,
            _ => Place::Field,
        };
        self.1 |= CLOSED.contains(&name.as_str());
        let shows = place == Place::Field && !["sort-object", "sort", "group-object", "out-string", "out-null"].contains(&name.as_str());
        let (mut args, mut class, mut key) = (0, false, String::new());
        loop {
            self.gap();
            if self.0.is_empty() || self.0.starts_with(['|', ';', ')', '\r', '\n']) {
                if place == Place::Cim && !class {
                    return None;
                }
                // «ForEach-Object Kill» вызывает метод: блок обязателен.
                return (!each || args > 0).then_some(());
            }
            if self.take(rx!(r"(?i)^(?:2>\$null|2>&1)(?=[\s|;)]|$)")).is_some() {
                continue;
            }
            if let Some(k) = self.take(rx!(r"^-[A-Za-z]+(?=[\s|;)]|$)")) {
                let k = k[1..].to_lowercase();
                if !(KEYS.contains(&k.as_str()) && !each || k == "process" && each || test && COMPARE.contains(&k.as_str())) {
                    return None;
                }
                key = k;
                continue;
            }
            // Вид даты: 'HH:mm', dd.MM.yyyy
            if key.ends_with("format") && self.take(rx!(r#"^(?:'[\w :.,/%+-]*'|"[\w :.,/%+-]*"|[\w:./%+][\w:./%+-]*)(?=[\s|;)]|$)"#)).is_some() {
                key.clear();
                continue;
            }
            loop {
                if blocks && self.0.starts_with("@{") {
                    self.table()?;
                    self.2 &= !shows;
                } else if blocks && self.0.starts_with('{') {
                    self.block()?;
                    self.2 &= !shows;
                } else if place == Place::Cim && !["filter", "namespace", "erroraction", "ea"].contains(&key.as_str()) {
                    let w = self.word(Place::Field)?;
                    if key != "property" {
                        // Класс ровно один: второе слово без ключа было бы списком свойств.
                        if class || !["", "class", "classname"].contains(&key.as_str()) || !CLASSES.contains(&w.as_str()) {
                            return None;
                        }
                        class = true;
                        self.2 |= matches!(w.as_str(), "win32_process" | "win32_service");
                    }
                } else if each {
                    return None;
                } else {
                    let w = self.word(place)?;
                    self.2 &= !(shows && !["first", "last", "skip", "excludeproperty", "width"].contains(&key.as_str()) && w.contains(char::is_alphabetic));
                }
                args += 1;
                if !self.eat(",") {
                    break;
                }
                self.gap();
            }
            key.clear();
        }
    }
    /// @{n='Имя'; e={ … }}
    fn table(&mut self) -> Option<()> {
        self.eat("@{");
        loop {
            self.take(rx!(r"(?i)^(?:n|name|l|label|e|expression|descending|ascending|width|alignment|formatstring|f)(?=\s*=)"))?;
            if !self.eat("=") {
                return None;
            }
            self.gap();
            if self.0.starts_with('{') {
                self.block()?;
            } else {
                // Строка здесь может быть именем свойства.
                let v = self.take(rx!(r#"(?i)^(?:'[^'\r\n]*'|"[^"$`\r\n]*"|\$true|\$false|\d+)(?=[\s;}]|$)"#))?;
                if private(&v) || v.contains(['*', '?', '[']) {
                    return None;
                }
            }
            if self.eat("}") {
                return Some(());
            }
            if !self.eat(";") {
                return None;
            }
        }
    }
    fn block(&mut self) -> Option<()> {
        self.eat("{");
        self.sum(0)?;
        while self.eat(",") {
            self.sum(0)?;
        }
        self.eat("}").then_some(())
    }
    /// Выражение: значения и знаки между ними. Имени команды здесь взяться неоткуда.
    fn sum(&mut self, deep: usize) -> Option<()> {
        if deep > 12 {
            return None;
        }
        loop {
            while self.take(rx!(r"(?i)^(?:-not(?!\w)|!|\[(?:int|int64|long|double|decimal|string|datetime)\])")).is_some() {}
            if self.take(rx!(r"(?i)^\[math\]::round\(")).is_some() || self.eat("(") {
                self.sum(deep + 1)?;
                while self.eat(",") {
                    self.sum(deep + 1)?;
                }
                if !self.eat(")") {
                    return None;
                }
            } else {
                self.take(rx!(r#"(?i)^(?:'[^'\r\n]*'|"[^"$`\r\n]*"|\$(?:_|true|false|null)(?![\w:])|\d+(?:\.\d+)?(?:[kmgtp]b)?(?![\w.]))"#))?;
            }
            while self.0.starts_with('.') {
                if private(&self.take(rx!(r"^\.[A-Za-z]\w*(?![\w(\[:])"))?) {
                    return None;
                }
            }
            self.gap();
            if self.take(rx!(r"^[*/%+](?![=+])|^-(?=[\s(\d$])")).is_some() {
                continue;
            }
            match self.take(rx!(r"^-[A-Za-z]+(?=[\s('\x22])")) {
                Some(w) if COMPARE.contains(&w[1..].to_lowercase().as_str()) => {}
                Some(_) => return None,
                None => return Some(()),
            }
        }
    }
    /// Имя, число или путь.
    fn word(&mut self, place: Place) -> Option<String> {
        // '\Processor(_Total)\% Processor Time' — счётчик этого компьютера, а не путь.
        if place == Place::Counter && self.take(rx!(r#"^(['\x22])\\[\w ()%/*.-]+\\[\w %/.-]+\1(?=[\s,|;)]|$)"#)).is_some() {
            return Some(String::new());
        }
        let w = match self.take(rx!(r#"^(?:'[^'\r\n]*'|"[^"$`\r\n]*")(?=[\s,|;)]|$)"#)) {
            Some(q) => q[1..q.len() - 1].to_string(),
            // «-Comp.evil» PowerShell разберёт как ключ и значение.
            None => self.take(rx!(r"^(?:-\d+|[\wА-Яа-яЁё?*.:\\/+][\wА-Яа-яЁё?*.:\\/+-]*)(?=[\s,|;)]|$)"))?,
        };
        let low = w.to_lowercase();
        if private(&low) || low.contains("..") || place == Place::Field && self.1 && low.contains(['*', '?', '[']) {
            return None;
        }
        // Из реестра — только автозапуск, вид окон и список программ.
        if let Some(rest) = low.strip_prefix("hkcu:").or(low.strip_prefix("hklm:")) {
            return is(rx!(r"^\\software\\(?:wow6432node\\)?microsoft\\windows\\currentversion\\(?:run|runonce|explorer\\advanced|explorer\\startupapproved(?:\\\w+)?|themes(?:\\personalize)?|uninstall(?:\\\*)?)\\?$"), rest).then_some(low.clone());
        }
        // Диск — одна буква; env:, cert:, «FileSystem::» и сетевые адреса не годятся.
        let path = is(rx!(r"^[a-z]:(?:[\\/]|$)"), &low);
        if low[if path { 2 } else { 0 }..].contains(':') || is(rx!(r"[\\/]{2}|^[\\/]"), &low) {
            return None;
        }
        Some(low)
    }
}

/// Символы, которые PowerShell понимает так же, как мы. Типографские кавычки «‘ ’ “ ”» для него — настоящие кавычки,
/// длинное тире — минус, поэтому перечислено разрешённое, а не опасное.
fn plain(script: &str) -> bool {
    script.chars().all(|c| matches!(c, ' '..='~' | '\t' | '\r' | '\n' | '«' | '»' | '№' | '°') || c.is_alphabetic())
}

/// Чужие командные строки и переменные окружения — место для паролей и ключей. Win32_Product не смотрит, а чинит установки.
fn private(word: &str) -> bool {
    is(rx!(r"(?i)commandline|environment|startinfo|arguments|win32_product$|keyprotector|recovery|^\W*(?:actions|pathname|members|\w*properties|ps(?:object|base|extended|adapted|standardmembers))\W*$"), word)
}

/// Целиком ли команда PowerShell — просмотр.
pub fn windows(script: &str) -> bool {
    if script.len() > 6000 || !plain(script) {
        return false;
    }
    // Обычные папки пишут через переменные: для разбора это просто путь.
    let plain = rx!(r"(?i)\$env:(?:userprofile|public|temp|tmp|systemdrive|windir|systemroot|programfiles|appdata|localappdata)(?![\w:])").replace_all(script.trim(), "C:").into_owned();
    let plain = rx!(r"(?i)\(\[(?:system\.)?environment\]::getfolderpath\((['\x22])(?:desktop|desktopdirectory|personal|mydocuments|mypictures|mymusic|myvideos|userprofile)\1\)\)").replace_all(&plain, "C:");
    // «$env:TEMP» целиком стало «C:», а «"$env:TEMP\x"» — «"C:\x"». Больше доллару в строках взяться неоткуда.
    let mut r = Reader(&plain, false, false);
    r.script().is_some()
}

/// Целиком ли команда терминала Mac или Linux — просмотр.
pub fn unix(script: &str) -> bool {
    if !is(rx!(r"^[\w \t./~%+=,:*|А-Яа-яЁё-]+$"), script.trim()) {
        return false; // кавычки, скобки, перенаправления, «;», «&», «$», перенос строки
    }
    script.trim().split('|').enumerate().all(|(i, part)| {
        let w: Vec<&str> = part.split_whitespace().collect();
        let Some((name, args)) = w.split_first() else { return false };
        let line = args.join(" ");
        let flags = |r: &fancy_regex::Regex| args.iter().all(|a| is(r, a));
        // Файлов эти команды не читают: им достаётся только вывод слева.
        if i > 0 {
            return match *name {
                "head" | "tail" => is(rx!(r"^(?:-n ?\d+|-\d+)?$"), &line),
                "sort" => is(rx!(r"^(?:-[nrhu]+|-k ?\d+(?:,\d+)?[nrh]*)?(?: (?:-[nrhu]+|-k ?\d+(?:,\d+)?[nrh]*))*$"), &line),
                "wc" => is(rx!(r"^(?:-[lwcm])?$"), &line),
                "uniq" => is(rx!(r"^(?:-c)?$"), &line),
                "grep" => is(rx!(r"^(?:-[ivcwEF]+ )*[\wА-Яа-яЁё.%][\wА-Яа-яЁё.%:-]*$"), &line),
                _ => false,
            };
        }
        match *name {
            "ls" => flags(rx!(r"^(?:-[A-Za-z1]+|[^-].*)$")),
            "df" => flags(rx!(r"^(?:-[hHkTPl]+|[^-].*)$")),
            "du" => flags(rx!(r"^(?:-[shackx]+|-d\d?|--max-depth=\d+|[^-].*)$")),
            "ps" => is(rx!(r"^(?:-e|-A|-ax|-(?:e|A|ax)o (?:(?:pid|ppid|user|comm|ucomm|%cpu|%mem|pcpu|pmem|rss|vsz|time|etime|stat|nice),?)+(?: (?:--sort=-?%?\w+|-r|-m))?)?$"), &line),
            "uptime" | "whoami" | "id" | "groups" | "vm_stat" | "lscpu" | "sensors" | "hostname" => args.is_empty(),
            "sw_vers" => is(rx!(r"^(?:-\w+)?$"), &line),
            "uname" => is(rx!(r"^(?:-[a-z]+)?$"), &line),
            "free" => is(rx!(r"^(?:-[hmgk])?$"), &line),
            "lsblk" => is(rx!(r"^(?:-[flmp]+)?$"), &line),
            "lsusb" | "lspci" => args.is_empty(),
            "system_profiler" => !args.is_empty() && flags(rx!(r"^SP(?:Hardware|Software|Displays|Storage|Memory|Power|USB|Audio|Bluetooth|Printers|Applications|NVMe|SerialATA)DataType$")),
            "date" => is(rx!(r"^(?:\+\S+)?$"), &line),
            "pmset" => is(rx!(r"^-g(?: (?:batt|ps|therm|sched|custom|live|cap|assertions))?$"), &line),
            "networksetup" => is(rx!(r"^-(?:listallhardwareports|listallnetworkservices|getairportnetwork \w+|getairportpower \w+|getinfo \w[\w-]*(?: \w[\w-]*)*|getdnsservers \w[\w-]*(?: \w[\w-]*)*)$"), &line),
            "nmcli" => ["", "general", "general status", "radio", "radio wifi", "radio all", "device", "device status", "dev", "dev status", "connection", "connection show", "con show", "device wifi", "device wifi list", "dev wifi", "dev wifi list"].contains(&line.as_str()),
            "top" => is(rx!(r"^(?:-l ?1(?: -n ?\d+)?(?: -o (?:cpu|mem|rsize))?|-b ?n ?1|-b -n ?1)$"), &line),
            "pgrep" => is(rx!(r"^(?:-[ilx]+ )?[\w.]+$"), &line),
            "cat" => is(rx!(r"^/proc/(?:meminfo|cpuinfo|loadavg|uptime|version)$"), &line),
            "defaults" => line == "read -g AppleInterfaceStyle",
            "mdfind" => is(rx!(r"^-name [\wА-Яа-яЁё.][\wА-Яа-яЁё. -]*$"), &line),
            "ip" => ["a", "addr", "address", "route", "r", "link"].contains(&line.as_str()),
            _ => false,
        }
    })
}
