//! Проверка подписи PGP: ровно столько, сколько нужно, чтобы убедиться, что список программ Claude Code составила Anthropic.
//!
//! Разбирается одна отдельная подпись версии 4, RSA и SHA-512, — такие стоят у их выпусков. Всё незнакомое — отказ.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};

/// Ключ «Anthropic Claude Code Release Signing», 31DD DE24 DDFA B679 F42D 7BD2 BAA9 29FF 1A7E CACE. Отпечаток опубликован в
/// code.claude.com/docs/en/setup, ключ взят из downloads.claude.ai/keys/claude-code.asc и сверен с ним 27.12.2026.
pub const ANTHROPIC: &str = "p28rSV5I8HmK8CK9GixBUZR/gtJxeOCsRXO4EJiej40jzBmQA3cWXGosVO82ZfFsRKVTtMC5iB/HH9sxjncrmYNWGroJNbx29m/FgYQBgkCXT4AfFl6rnnXqRGLZOerj/4AqE4yQ1GZbhBgR55Z7ro0ieKK8RHYUspBKAFHyWRhCCz6THW6YRbf0p/hG/08TOY6Sj3cJ7/AEoTRf9ZmVNX1k0KvbUSiVGpGY9OIHWgxRJUF2pArU4o/hk+sqGAgEUh8Bjvjwvz6+quLXPg+y0Y8Ugb1Fg6BUppam/zydYY/Q/+yNjnuF154gD1jEeeir8R5czs6zUHSbo2yXUpAsIdWYo5End8vGsluVmFExnUWm/fTVMGoM5Wm3v1VRepMydEnJ+atz4oQdmPQcKNAip5GJO2uyk++xFr9CpKvlR5jral92toYV/m+mur3va8ydamWBo/qG7/wt0sdS81IwH6lcu0SQ39rgKD+bdoPLv05EqVMYTFRI2QZEsWGYTMs0DOrfCIJFH50qyD0x4sWw1gEWeG3jDgY8cj2StZz+zjqzUd05CibcCzEAGm1EQg5y9D40tIsAU1OI7bpgQ9V0lC8lrqE7zJY66UK9Z1daA8jrdDi6migNjHFrXfT3V4QvMthCIO05q05SS3x2G3ZpIgmI+CePUPB1pDf+lhPkU1M=";
const E: [u8; 3] = [1, 0, 1];

fn cut<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (a, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(a)
}
fn two(b: &mut &[u8]) -> Option<usize> {
    cut(b, 2).map(|x| u16::from_be_bytes([x[0], x[1]]) as usize)
}

/// Подписан ли текст этим ключом. key — модуль RSA в base64.
pub fn signed(text: &[u8], armor: &str, key: &str) -> bool {
    check(text, armor, key).is_some()
}
fn check(text: &[u8], armor: &str, key: &str) -> Option<()> {
    let n = B64.decode(key).ok()?;
    // Между заголовком и телом — пустая строка; тело кончается строкой контрольной суммы «=xxxx».
    let inside = armor.replace("\r\n", "\n");
    let inside = inside.split_once("-----BEGIN PGP SIGNATURE-----")?.1.split_once("\n\n")?.1.split_once("-----END PGP SIGNATURE-----")?.0;
    let body: String = inside.lines().map(str::trim).take_while(|l| !l.starts_with('=')).collect();
    let raw = B64.decode(body).ok()?;
    let mut b = raw.as_slice();
    // Старый вид записи: подпись, длина в двух байтах.
    if cut(&mut b, 1)? != [0x89] {
        return None;
    }
    let len = two(&mut b)?;
    let p = cut(&mut b, len)?;
    let mut b = p;
    // Версия 4, подпись файла, RSA, SHA-512.
    if cut(&mut b, 4)? != [4, 0, 1, 10] {
        return None;
    }
    let hashed = two(&mut b)?;
    cut(&mut b, hashed)?;
    let covered = p.get(..6 + hashed)?;
    let free = two(&mut b)?;
    cut(&mut b, free)?;
    cut(&mut b, 2)?;
    let bits = two(&mut b)?;
    let s = cut(&mut b, bits.div_ceil(8))?;
    if !b.is_empty() || s.len() > n.len() {
        return None;
    }
    let mut sign = vec![0; n.len() - s.len()];
    sign.extend(s);
    let mut all = text.to_vec();
    all.extend(covered);
    all.extend([4, 0xff]);
    all.extend((covered.len() as u32).to_be_bytes());
    ring::signature::RsaPublicKeyComponents { n: n.as_slice(), e: &E[..] }.verify(&ring::signature::RSA_PKCS1_2048_8192_SHA512, &all, &sign).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    // Настоящий список и подпись выпуска 2.1.358.
    const TEXT: &[u8] = include_bytes!("../tests/claude-manifest.json");
    const SIGN: &str = include_str!("../tests/claude-manifest.json.sig");
    #[test]
    fn the_real_release_is_recognised_and_a_changed_one_is_not() {
        assert!(signed(TEXT, SIGN, ANTHROPIC));
        assert!(signed(TEXT, &SIGN.replace('\n', "\r\n"), ANTHROPIC));
        let mut bad = TEXT.to_vec();
        bad[100] ^= 1;
        assert!(!signed(&bad, SIGN, ANTHROPIC));
        for s in ["", "<html>", &SIGN[..200], &SIGN.replace("Q/8D2I", "Q/8D2J")] {
            assert!(!signed(TEXT, s, ANTHROPIC));
        }
        let other = B64.encode([0xffu8; 512]);
        assert!(!signed(TEXT, SIGN, &other) && !signed(TEXT, SIGN, "") && !signed(b"", SIGN, ANTHROPIC));
    }
}
