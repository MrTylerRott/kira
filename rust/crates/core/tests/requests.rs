//! Числа для «Монитора» из ответа модели: своего llama-server и сервера, который сообщает только итог.
use kira_core::llm::{msg, Llm};
use kira_core::requests::{active, look, pace};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Сервер, который отдаёт куски ответа по команде теста.
fn serve() -> (String, Sender<Option<Value>>, Receiver<Value>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    let (tx, rx) = channel::<Option<Value>>();
    let (seen, asked) = channel();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut head, mut n) = (String::new(), 0);
            r.read_line(&mut head).unwrap();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) < 3 { break }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") { n = v.trim().parse().unwrap() }
            }
            let mut b = vec![0; n];
            r.read_exact(&mut b).unwrap();
            if head.starts_with("GET") {
                let v = json!({"data": [{"id": "qwen"}]}).to_string();
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{v}", v.len());
                continue;
            }
            seen.send(serde_json::from_slice(&b).unwrap()).unwrap();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            while let Ok(Some(v)) = rx.recv() { let _ = write!(s, "data: {v}\n\n"); }
            let _ = write!(s, "data: [DONE]\n\n");
        }
    });
    (url, tx, asked)
}

#[test]
fn numbers_of_a_request() {
    let (url, tx, asked) = serve();
    let own = Llm::at(url.clone(), String::new(), "qwen".into());
    let say = |t: &str, n: u64| json!({"choices": [{"delta": {"content": t}}], "timings": {"prompt_n": 900, "cache_n": 100, "prompt_per_second": 1800.0, "predicted_n": n, "predicted_per_second": 40.0}});
    // свой движок: ход чтения, скорость по ходу ответа, повторно взятые токены
    tx.send(Some(json!({"choices": [{"delta": {"role": "assistant"}}], "prompt_progress": {"total": 1000, "cache": 100, "processed": 550, "time_ms": 250}}))).unwrap();
    tx.send(Some(say("При", 1))).unwrap();
    let mut it = own.stream(&[msg("user", "привет")], false, 64).unwrap();
    let body = asked.recv().unwrap();
    assert!(body["return_progress"] == true && body["timings_per_token"] == true);
    assert_eq!(it.next().unwrap().unwrap_or_default(), "При");
    let r = look().0[0].clone();
    assert!(active(r.state) && r.state == "writing" && r.prompt == Some(1000) && r.reused == Some(100) && r.read == Some(550) && r.limit == 64, "{r:?}");
    tx.send(Some(say("вет", 21))).unwrap();
    it.next();
    assert_eq!(pace(), (Some(40.0), None));
    tx.send(Some(json!({"choices": [{"delta": {}, "finish_reason": "length"}]}))).unwrap();
    tx.send(None).unwrap();
    assert!(it.next().is_none());
    drop(it);
    let (list, t) = look();
    assert!(list[0].state == "max" && list[0].written == Some(21) && list[0].write_tps == Some(40.0) && list[0].first_s.is_some(), "{:?}", list[0]);
    assert!(t.requests == 1 && t.prompt == 1000 && t.reused == 100 && t.reusing == 1 && t.written == 21, "{t:?}");
    assert_eq!((t.read_tps.unwrap().round(), t.write_tps.unwrap().round()), (1800.0, 40.0));
    assert_eq!(pace(), (None, None));

    // Strata сообщает только итог, лишних полей ей не посылаем
    let other = Llm::at(url, String::new(), "qwen".into()).as_foreign();
    tx.send(Some(json!({"choices": [{"delta": {"content": "а"}}]}))).unwrap();
    let mut it = other.stream(&[msg("user", "привет")], false, 64).unwrap();
    assert!(asked.recv().unwrap().get("return_progress").is_none());
    it.next();
    let began = std::time::Instant::now();
    std::thread::sleep(std::time::Duration::from_millis(200));
    tx.send(Some(json!({"choices": [{"delta": {"content": "б"}, "finish_reason": "stop"}]}))).unwrap();
    it.next();
    let real = 20.0 / began.elapsed().as_secs_f64(); // сон на занятой машине длится дольше заказанного
    tx.send(Some(json!({"choices": [], "usage": {"prompt_tokens": 70, "completion_tokens": 21, "prompt_tokens_details": {"cached_tokens": 50}}}))).unwrap();
    tx.send(None).unwrap();
    assert!(it.next().is_none());
    drop(it);
    let r = look().0[0].clone();
    assert!(r.state == "done" && r.prompt == Some(70) && r.reused == Some(50) && r.written == Some(21), "{r:?}");
    let v = r.write_tps.unwrap();
    assert!((v / real - 1.0).abs() < 0.15, "20 токенов, на самом деле {real:.0} в секунду, а не {v}");

    // ответ бросили на полуслове
    tx.send(Some(json!({"choices": [{"delta": {"content": "а"}}]}))).unwrap();
    let mut it = other.stream(&[msg("user", "привет")], false, 64).unwrap();
    it.next();
    drop(it);
    assert_eq!(look().0[0].state, "stopped");
    assert_eq!(look().1.requests, 3);
}
