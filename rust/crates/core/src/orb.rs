//! Когда кружок виден на экране.

/// Должен ли кружок быть на экране. open — открыт ли он в режиме «прятать при щелчке мимо».
pub fn wanted(kind: &str, open: bool, mode: &str, was: &str, away: bool) -> (bool, bool) {
    let active = |m: &str| matches!(m, "listen" | "think" | "speak" | "ask");
    let mut open = open;
    if active(mode) && !active(was) {
        open = true; // позвали или заговорила — показывается сам
    }
    // Пока выполняется просьба, щёлкает и сама Кира: такие щелчки его не прячут.
    if away && !matches!(mode, "think" | "ask") {
        open = false;
    }
    (kind == "top" || (kind == "auto" && open), open)
}

#[cfg(test)]
mod tests {
    use super::wanted;
    #[test]
    fn when_the_orb_is_seen() {
        assert_eq!(wanted("top", false, "idle", "idle", true).0, true); // поверх всех: щелчок не прячет
        assert_eq!(wanted("tray", true, "speak", "idle", false).0, false);
        assert_eq!(wanted("auto", true, "idle", "idle", true), (false, false)); // щёлкнули мимо
        assert_eq!(wanted("auto", false, "idle", "idle", false), (false, false)); // и он не возвращается сам
        assert_eq!(wanted("auto", false, "listen", "idle", false), (true, true)); // пока не позвали
        assert_eq!(wanted("auto", true, "think", "think", true), (true, true)); // щёлкает сама Кира
        assert_eq!(wanted("auto", true, "speak", "speak", true), (false, false));
        assert_eq!(wanted("auto", false, "listen", "speak", false), (false, false)); // спрятали во время ответа
    }
}
