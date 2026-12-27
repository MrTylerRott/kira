//! Собирает crates/core/data/catalog.json: настоящие размеры, суммы и строение моделей с Hugging Face.
use kira_core::catalog::{Entry, Hub};
use serde_json::{json, Value};

pub fn run(list: &str, out: &str) {
    let list: Value = serde_json::from_str(&std::fs::read_to_string(list).unwrap()).unwrap();
    let hub = Hub::default();
    let mut models = vec![];
    for m in list["models"].as_array().unwrap() {
        let mut e: Entry = serde_json::from_value(json!({"repo": m["repo"], "rev": "", "title": m["title"], "maker": m["maker"], "about": m["about"], "license": m["license"], "good": m["good"], "rank": m["rank"], "released": m["released"], "builds": []})).unwrap();
        let (rev, builds) = match hub.builds(&e.repo) {
            Ok(x) => x,
            Err(why) => {
                println!("ПРОПУСК {}: {why}", e.repo);
                continue;
            }
        };
        e.rev = rev;
        for want in m["quants"].as_array().unwrap().iter().filter_map(Value::as_str) {
            let Some(mut b) = builds.iter().find(|b| b.quant == want).cloned() else {
                println!("  нет {want} в {}: {:?}", e.repo, builds.iter().map(|b| &b.quant).collect::<Vec<_>>());
                continue;
            };
            match hub.profile(&e.repo, &e.rev, &b) {
                Ok(p) => {
                    println!("{} {want}: {:.2} ГБ, {} слоёв, обычных {:.2}, экспертов {:.2} ({}/{}), вход {:.2}, KV {} + окно {} ({}), контекст {}", e.title, b.size as f64 / 1e9, p.layers, p.dense as f64 / 1e9, p.experts as f64 / 1e9, p.expert_used, p.expert_count, p.input as f64 / 1e9, p.kv, p.kv_window, p.window, p.ctx_max);
                    b.profile = Some(p);
                    e.builds.push(b);
                }
                Err(why) => println!("  {want}: {why}"),
            }
        }
        models.push(e);
    }
    std::fs::write(out, serde_json::to_string_pretty(&json!({"made": list["made"], "models": models})).unwrap()).unwrap();
}
