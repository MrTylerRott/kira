"""Плагин pytest: записывает вызовы чистых функций Python-версии и их ответы — эталон для Rust.

uv run pytest -p golden_rec tests   (PYTHONPATH=rust/tools)
"""
import dataclasses, functools, json, os
import helper.ru as ru, helper.actions as actions, helper.safety as safety, helper.instant as instant

SEEN = {}

def plain(x):
    if dataclasses.is_dataclass(x) and not isinstance(x, type):
        return {f.name: plain(getattr(x, f.name)) for f in dataclasses.fields(x) if f.name not in ("window", "taken")}
    if isinstance(x, (list, tuple)):
        return [plain(i) for i in x]
    if isinstance(x, dict):
        return {k: plain(v) for k, v in x.items()}
    return x

def wrap(mod, name, label=None):
    fn = getattr(mod, name)
    @functools.wraps(fn)
    def go(*a, **k):
        r = fn(*a, **k)
        if len(json.dumps(plain(a), ensure_ascii=False, default=str)) < 4000:
            SEEN.setdefault(label or name, {})[json.dumps([plain(a), k], ensure_ascii=False, default=str)] = plain(r)
        return r
    setattr(mod, name, go)

for n in ("norm", "number", "latin", "ratio", "similar", "shown", "words", "spell", "feminine"):
    wrap(ru, n)
for m in (instant, safety, actions):
    for n in ("norm", "number"):
        if hasattr(m, n):
            setattr(m, n, getattr(ru, n))
wrap(actions, "parse_line"); wrap(instant, "match"); wrap(instant, "combo")
for n in ("judge", "canon_keys", "printable"):
    wrap(safety, n)

def pytest_collection_finish(session):
    pass

import helper.core as core, helper.executor as ex, helper.brains as brains
wrap(core, "strip_name"); wrap(ex, "labels"); wrap(ex, "by_label"); wrap(ex, "by_voice"); wrap(brains, "wants_hard")

def pytest_sessionfinish(session):
    phrases = sorted({json.loads(k)[0][0] for n in ("norm", "strip_name") for k in SEEN.get(n, {}) if isinstance(json.loads(k)[0][0], str)})
    marks = {}
    for p in phrases:
        s = ru.norm(p)
        marks[s] = [bool(getattr(instant, n).match(s)) for n in ("STOP", "SHUSH", "YES", "YES_VOICE", "NO", "BYE", "REPEAT")]
        instant.match(p); ru.spell(p); core.strip_name(p, "Кира"); core.strip_name(p, "Ассистент"); brains.wants_hard(p); ru.feminine(p)
    out = {n: [[*json.loads(k), v] for k, v in d.items()] for n, d in SEEN.items()}
    out["marks"] = [[k, v] for k, v in marks.items()]
    with open(os.environ["GOLDEN"], "w", encoding="utf-8") as f:
        json.dump(out, f, ensure_ascii=False, separators=(",", ":"))
    print({n: len(v) for n, v in out.items()})
