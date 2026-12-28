//! Rust отвечает так же, как Python-версия 0.4.0: эталон записан из её тестов (tools/golden_rec.py).
use kira_core::{actions::*, brains, core, executor, instant, ru, safety, screen::Element};
use serde_json::{json, Value};

fn action(a: &Action) -> Value {
    let args = match &a.act {
        Act::Open { name, loose } if a.by == Origin::User => json!({"name": name, "loose": loose}),
        Act::Open { name, .. } => json!({"name": name}),
        Act::Site(u) => json!({"url": u}),
        Act::Search(q) => json!({"query": q}),
        Act::Find { query, open } if a.by == Origin::User => json!({"query": query, "open": open}),
        Act::Find { query, .. } => json!({"query": query}),
        Act::Click { name, double, right } => json!({"name": name, "double": double, "right": right}),
        Act::Type(t) | Act::Say(t) | Act::Done(t) => json!({"text": t}),
        Act::Press(k) => json!({"keys": k}),
        Act::Scroll { up, pages } => json!({"dir": if *up {"up"} else {"down"}, "pages": pages}),
        Act::Volume { op, value } if *op == "set" => json!({"op": op, "value": value}),
        Act::Volume { op, .. } | Act::Media { op, .. } | Act::Window(op) | Act::Power(op) => json!({"op": op}),
        Act::Timer { seconds, label } => json!({"seconds": seconds, "label": label}),
        Act::Wait(ms) => json!({"ms": ms}),
        Act::Screenshot | Act::Time | Act::Date | Act::Load | Act::Clock | Act::Hard => json!({}),
        // В Python-версии этого не было.
        Act::Close { name, .. } => json!({"name": name}),
        Act::Set { what, value } => json!({"what": what, "value": value}),
        Act::Play { what, app } => json!({"what": what, "app": app}),
        Act::Run { script, .. } => json!({"script": script}),
        Act::Ask(t) => json!({"text": t}),
    };
    json!({"kind": a.kind(), "args": args, "origin": if a.by == Origin::User {"user"} else {"model"}})
}

fn st(v: &'static str, all: &[&'static str]) -> &'static str {
    all.iter().find(|x| **x == v).copied().unwrap_or("?")
}

fn back(v: &Value) -> Action {
    let g = |k: &str| v["args"][k].as_str().unwrap_or("").to_string();
    let b = |k: &str| v["args"][k].as_bool().unwrap_or(false);
    let op: &'static str = Box::leak(g("op").into_boxed_str());
    let op = st(op, &["up", "down", "mute", "set", "playpause", "next", "prev", "close", "minimize", "maximize", "restore", "shutdown", "restart", "sleep", "lock", "abort"]);
    let act = match v["kind"].as_str().unwrap() {
        "open" => Act::Open { name: g("name"), loose: b("loose") },
        "site" => Act::Site(g("url")),
        "search" => Act::Search(g("query")),
        "find" => Act::Find { query: g("query"), open: b("open") },
        "click" => Act::Click { name: g("name"), double: b("double"), right: b("right") },
        "type" => Act::Type(g("text")),
        "press" => Act::Press(g("keys")),
        "scroll" => Act::Scroll { up: g("dir") == "up", pages: 1.0 },
        "volume" => Act::Volume { op, value: v["args"]["value"].as_u64().unwrap_or(0) as u32 },
        "media" => Act::Media { op, app: String::new() },
        "window" => Act::Window(op),
        "power" => Act::Power(op),
        "timer" => Act::Timer { seconds: v["args"]["seconds"].as_u64().unwrap_or(1), label: g("label") },
        "wait" => Act::Wait(1),
        "time" => Act::Time,
        "date" => Act::Date,
        "screenshot" => Act::Screenshot,
        k => panic!("{k}"),
    };
    Action { act, by: if v["origin"] == "model" { Origin::Model } else { Origin::User } }
}

fn context(v: &Value) -> safety::Context {
    let g = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let b = |k: &str| v[k].as_bool().unwrap_or(false);
    safety::Context {
        app: g("app"), title: g("title"), target: g("target"), target_kind: g("target_kind"), password: b("password"),
        focus_name: g("focus_name"), focus_kind: g("focus_kind"), browser: b("browser"), has_send: b("has_send"),
        dialog: b("dialog"), console: b("console"),
    }
}

fn items(v: &Value) -> Vec<Element> {
    v.as_array().unwrap().iter().map(|e| Element {
        name: e["name"].as_str().unwrap().into(), kind: e["kind"].as_str().unwrap().into(),
        x: e["x"].as_i64().unwrap() as i32, y: e["y"].as_i64().unwrap() as i32, ..Default::default()
    }).collect()
}

fn found(e: Option<&Element>) -> Value {
    e.map_or(Value::Null, |e| json!([e.name, e.kind, e.x, e.y]))
}

#[test]
fn same_as_python() {
    let all: Value = serde_json::from_str(include_str!("golden.json")).unwrap();
    let mut bad = vec![];
    let mut n = 0;
    for (name, rows) in all.as_object().unwrap() {
        for row in rows.as_array().unwrap() {
            if name == "marks" {
                let s = row[0].as_str().unwrap();
                let got = json!([instant::stop(s), instant::shush(s), instant::yes(s), instant::yes_voice(s), instant::no(s), instant::bye(s), instant::repeat(s)]);
                n += 1;
                if got != row[1] { bad.push(format!("marks {s:?}: {got} вместо {}", row[1])); }
                continue;
            }
            let (a, k, want) = (&row[0], &row[1], &row[2]);
            let s = |i: usize| a[i].as_str().unwrap_or("");
            let close = |x: f64| (x - want.as_f64().unwrap()).abs() < 1e-9;
            let (got, ok) = match name.as_str() {
                "norm" => { let r = json!(ru::norm(s(0))); (r.clone(), &r == want) }
                "number" => { let r = json!(ru::number(s(0))); (r.clone(), &r == want) }
                "latin" => { let r = json!(ru::latin(s(0))); (r.clone(), &r == want) }
                "ratio" => { let r = ru::ratio(s(0), s(1)); (json!(r), close(r)) }
                "similar" => { let r = ru::similar(s(0), s(1)); (json!(r), close(r)) }
                "shown" => { let r = json!(ru::shown(s(0), a[1].as_u64().or(k["limit"].as_u64()).unwrap_or(70) as usize)); (r.clone(), &r == want) }
                "words" => { let r = json!(ru::words(a[0].as_u64().unwrap(), a[1].as_bool().or(k["female"].as_bool()).unwrap_or(false))); (r.clone(), &r == want) }
                "spell" => { let r = json!(ru::spell(s(0))); (r.clone(), &r == want) }
                "feminine" => { let r = json!(ru::feminine(s(0))); (r.clone(), &r == want) }
                "parse_line" => { let r = parse_line(s(0)).map_or(Value::Null, |x| action(&x)); (r.clone(), &r == want) }
                "match" => { let r = instant::match_(s(0)).map_or(Value::Null, |x| action(&x)); (r.clone(), &r == want) }
                "combo" => { let r = json!(instant::combo(s(0))); (r.clone(), &r == want) }
                "canon_keys" => { let r = json!(safety::canon_keys(s(0))); (r.clone(), &r == want) }
                "printable" => { let r = json!(safety::printable(s(0))); (r.clone(), &r == want) }
                "strip_name" => { let r = json!(core::strip_name(s(0), s(1))); (r.clone(), &r == want) }
                "wants_hard" => { let r = json!(brains::wants_hard(s(0))); (r.clone(), &r == want) }
                "labels" => { let r = json!(executor::labels(&items(&a[0]))); (r.clone(), &r == want) }
                "by_label" | "by_voice" => {
                    let it = items(&a[0]);
                    let r = found(if name == "by_label" { executor::by_label(&it, s(1)) } else { executor::by_voice(&it, s(1)) });
                    let w = if want.is_null() { Value::Null } else { json!([want["name"], want["kind"], want["x"], want["y"]]) };
                    (r.clone(), r == w)
                }
                "judge" => {
                    let r = match safety::judge(&back(&a[0]), &context(&a[1])) {
                        safety::Verdict::Allow => json!({"decision": "allow", "why": "", "retry": false}),
                        safety::Verdict::Confirm(w) => json!({"decision": "confirm", "why": w, "retry": false}),
                        safety::Verdict::Deny { why, retry } => json!({"decision": "deny", "why": why, "retry": retry}),
                    };
                    (r.clone(), &r == want)
                }
                other => panic!("нет сравнения для {other}"),
            };
            n += 1;
            if !ok { bad.push(format!("{name} {a}: {got} вместо {want}")); }
        }
    }
    println!("сверено вызовов: {n}, расхождений: {}", bad.len());
    assert!(n > 3000, "эталон неполон: {n}");
    assert!(bad.is_empty(), "{}", bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
}
