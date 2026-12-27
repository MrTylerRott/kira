//! Claude по подписке: вместо настоящего Claude Code — сценарий, который записывает, как его позвали.
#![cfg(unix)]
use kira_core::cli::Cli;
use kira_core::llm::{msg, Trouble};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

const FAKE: &str = r#"#!/bin/bash
echo "$@" >> "$FAKE_LOG.args"; env | grep -E "^(ANTHROPIC|CLAUDE)" >> "$FAKE_LOG.env"; pwd >> "$FAKE_LOG.pwd"
IFS= read -r line || exit 0
echo "$line" >> "$FAKE_LOG.in"
say() { echo "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}}"; }
echo '{"type":"system","subtype":"init","tools":[]}'
case "$line" in
  *лимит*) echo '{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":4102444800}}'; echo '{"type":"result","is_error":true,"result":"You have hit your limit"}';;
  *вход*) echo '{"type":"result","is_error":true,"result":"Not logged in · Please run /login"}';;
  *молчит*) ;;
  *висит*) sleep 600;;
  *доплата*) say 'да'; echo '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","isUsingOverage":true,"resetsAt":4102444800}}'; echo '{"type":"result","is_error":false,"result":"да","usage":{}}';;
  *) echo 'не json'; say 'done \"Во'; say 'семь.\"'; echo '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"}}'; echo '{"type":"result","is_error":false,"result":"done","usage":{"input_tokens":5,"cache_read_input_tokens":900,"output_tokens":12}}';;
esac
"#;

#[test]
fn subscription_is_used_through_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, log) = (dir.path().join("bin/claude"), dir.path().join("log"));
    std::fs::create_dir(dir.path().join("bin")).unwrap();
    std::fs::write(&exe, FAKE).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Один тест на файл: переменные окружения никто больше не читает.
    std::env::set_var("KIRA_CLAUDE", &exe);
    std::env::set_var("FAKE_LOG", &log);
    std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-secret");
    std::env::set_var("CLAUDE_CODE_USE_BEDROCK", "1");
    let read = |ext: &str| std::fs::read_to_string(log.with_extension(ext)).unwrap_or_default();
    let cli = Arc::new(Cli::new(dir.path(), |_, b| Ok(b.to_vec()), |_, b| Ok(b.to_vec())));
    let ask = |t: &str| -> Result<String, Trouble> { cli.stream(&[msg("system", "правила"), msg("user", t)], "claude-haiku-5-5", "low")?.collect() };
    assert_eq!(ask("Сколько планет?").unwrap(), "done \"Восемь.\"");
    let args = read("args");
    for a in ["-p", "--input-format stream-json", "--output-format stream-json", "--tools ", "--strict-mcp-config", "--no-session-persistence", "--model claude-haiku-5-5", "--effort low", "--system-prompt-file"] {
        assert!(args.contains(a), "нет {a}: {args}");
    }
    assert_eq!(std::fs::read_to_string(dir.path().join("claude/rules.txt")).unwrap(), "правила");
    assert!(!args.contains("Сколько планет"), "просьба не должна быть видна в списке процессов");
    assert!(read("in").contains("Сколько планет?") && read("pwd").trim().ends_with("/claude"));
    assert_eq!(read("env"), "", "ключ из окружения списал бы деньги мимо подписки");
    // Следующий запуск уже открыт заранее.
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(read("args").matches("--model").count(), 2);
    assert_eq!(ask("Ещё раз").unwrap(), "done \"Восемь.\"");
    // Снимок и разговор из нескольких сообщений.
    let mut m = msg("user", "Что на снимке?");
    m.image = Some("data:image/jpeg;base64,QUJD".into());
    let _: String = cli.stream(&[msg("system", "правила"), msg("user", "Привет"), msg("assistant", "Здравствуйте"), m], "claude-haiku-5-5", "low").unwrap().map(|p| p.unwrap()).collect();
    let last = read("in").lines().last().unwrap().to_string();
    assert!(last.contains(r#""data":"QUJD""#) && last.contains("Собеседник: Привет") && last.contains("Ты: Здравствуйте"), "{last}");
    assert!(matches!(ask("вход"), Err(Trouble::Off(t)) if t.contains("не вошла в ваш Claude")));
    assert!(ask("молчит").is_err());
    // Зависший ответ обрывается сразу, как только человек сказал «стоп».
    let (c2, began) = (cli.clone(), std::time::Instant::now());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        c2.cut();
    });
    assert_eq!(ask("висит").unwrap(), "");
    assert!(began.elapsed() < Duration::from_secs(5));
    // Ошибка со словом limit — ещё не лимит подписки.
    assert!(cli.limit().is_none());
    // Лимит запоминается: впустую больше не спрашиваем.
    assert!(matches!(ask("лимит"), Err(Trouble::Off(t)) if t.contains("Лимит подписки")));
    let n = read("in").lines().count();
    assert!(matches!(ask("Сколько планет?"), Err(Trouble::Off(t)) if t.contains("откроется 1 января в")));
    assert_eq!(read("in").lines().count(), n);
    // Доплата сверх подписки: ответ дочитываем, но дальше не тратим.
    let other = Arc::new(Cli::new(dir.path(), |_, b| Ok(b.to_vec()), |_, b| Ok(b.to_vec())));
    let said: String = other.stream(&[msg("user", "доплата")], "claude-haiku-5-5", "low").unwrap().map(|p| p.unwrap()).collect();
    assert_eq!(said, "да");
    assert!(other.limit().is_some());
}
