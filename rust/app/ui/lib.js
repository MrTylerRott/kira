import { html as plain, render, useState, useEffect, useRef, useCallback } from './preact.js';
export { render, useState, useEffect, useRef, useCallback };
const T = window.__TAURI__;
/** Команда ядру. В программе — через Tauri, при разработке — через местный сервер. */
export async function call(cmd, args = {}) {
  if (T) return T.core.invoke('call', { cmd, args });
  const r = await fetch('/call', { method: 'POST', body: JSON.stringify({ cmd, args }) });
  const v = await r.json();
  if (v.error !== undefined) throw v.error;
  return v.ok;
}
/** Перевод окна. Весь текст в программе русский; по-английски его заменяем в одном месте, когда строится страница.
    Таблица та же, что у ядра: русская фраза, английская, {} — подстановка. В русском окне она пустая. */
const words = await (async () => { for (let i = 0; i < 20; i++) try { return await call('words'); } catch { await new Promise(r => setTimeout(r, 150)); } return []; })();
export const EN = words.length > 0;
document.documentElement.lang = EN ? 'en' : 'ru';
const exact = new Map(words.filter(w => !w[0].includes('{}'))), made = words.filter(w => w[0].includes('{}')).map(([ru, en]) => [ru.split('{}'), en]).sort((a, b) => b[0].join('').length - a[0].join('').length);
const known = new Map(), CY = /[А-Яа-яЁё]/;
const holes = (p, t) => { if (!t.startsWith(p[0])) return null; let rest = t.slice(p[0].length); const out = []; for (let i = 1; i < p.length; i++) { const at = i === p.length - 1 ? (rest.endsWith(p[i]) ? rest.length - p[i].length : -1) : rest.indexOf(p[i]); if (at < 1) return null; out.push(rest.slice(0, at)); rest = rest.slice(at + p[i].length); } return out; };
function turn(text, deep) {
  const t = text.trim(); if (deep > 5 || !CY.test(t)) return text;
  const around = x => text.slice(0, text.length - text.trimStart().length) + x + text.slice(text.trimEnd().length);
  if (exact.has(t)) return around(exact.get(t));
  // Заготовка могла совпасть случайно: осталось непереведённое — пробуем по частям, а это бережём.
  let spare; for (const [p, en] of made) { const h = holes(p, t); if (h) { const v = h.map(x => turn(x, deep + 1)); let i = 0; const s = around(en.replace(/\{(\d*)\}/g, (_, n) => v[n ? n - 1 : i++] ?? '')); if (!CY.test(s)) return s; spare = s; break; } }
  for (const by of [/( · )/, /((?<=[.!?…])\s+)/, /(, )/]) { const parts = t.split(by); if (parts.length > 1) { const s = around(parts.map(x => turn(x, deep + 1)).join('')); if (!CY.test(s) || (!spare && s !== text)) return s; } }
  return spare ?? text;
}
/** Фраза на языке окна. */
export const tr = t => { if (!EN || typeof t !== 'string' || !CY.test(t)) return t; let v = known.get(t); if (v === undefined) { v = turn(t, 0); if (known.size > 4000) known.clear(); known.set(t, v); } return v; };
/** Вопрос с большой буквы. Сначала перевод: в таблице он начинается с маленькой. */
export const asking = q => { const t = tr(q); return t[0].toUpperCase() + t.slice(1) + '?'; };
const SAID = ['title', 'aria-label', 'placeholder', 'alt'];
/** Слова человека и ответы модели не переводим: у таких мест стоит data-raw. */
const walk = n => { if (typeof n === 'string') return tr(n); if (Array.isArray(n)) { for (let i = 0; i < n.length; i++) n[i] = walk(n[i]); return n; }
  const p = n?.props; if (!p || 'data-raw' in p) return n; for (const k of SAID) if (k in p) p[k] = tr(p[k]); if (p.children !== undefined) p.children = walk(p.children); return n; };
export const html = EN ? (...a) => walk(plain(...a)) : plain;
const LOCALE = EN ? 'en-US' : 'ru-RU';
export const day = s => new Date(s * 1000).toLocaleDateString(LOCALE, { day: 'numeric', month: 'long' });
export const at = ms => new Date(ms).toLocaleTimeString(EN ? 'en-GB' : 'ru-RU');

/** Команда самому окну: выбрать папку, показать, закрыть. */
export const shell = (cmd, args = {}) => T ? T.core.invoke(cmd, args) : cmd.startsWith('pick_') ? Promise.resolve(prompt('Путь')) : Promise.resolve(null);
/** Тащить окно за собой; x, y — за какое место окна взялись. В Windows за мышью ведём сами: системное перетаскивание забирает фокус у окна, где человек печатает. Палец и перо остаются системе. */
export const drag = (x, y, by) => T && (by === 'mouse' && navigator.userAgent.includes('Windows') ? shell('carry', { x: x * devicePixelRatio, y: y * devicePixelRatio }) : T.window.getCurrentWindow().startDragging());
/** Обновление: появилось, скачивается, ставится. В браузере разработчика его нет. */
export function useUpdate() {
  const [u, set] = useState(null);
  useEffect(() => { if (!T) return; shell('update_state').then(set).catch(() => {}); const off = T.event.listen('update', e => set(e.payload)); return () => { off.then(f => f()); }; }, []);
  return u;
}
export const listen = (name, f) => T ? T.event.listen(name, e => f(e.payload)) : Promise.resolve(() => {});

const sprite = fetch('icons.svg').then(r => r.text()).then(t => { const d = document.createElement('div'); d.innerHTML = t; document.body.prepend(d); });
void sprite;
export const I = ({ n }) => html`<svg class="i" aria-hidden="true"><use href=${'#i-' + n}></use></svg>`;

const nf = d => new Intl.NumberFormat(LOCALE, { maximumFractionDigits: d, minimumFractionDigits: d });
const n0 = nf(0), n1 = nf(1);
export const gb = b => { const g = b / 1e9; return (g >= 100 ? n0 : n1).format(g) + ' ГБ'; };
export const gib = b => { const g = b / 2 ** 30; return (g >= 100 ? n0 : n1).format(g); };
export const mbs = b => b >= 1e9 ? n1.format(b / 1e9) + ' ГБ/с' : n0.format(b / 1e6) + ' МБ/с';
export const num = (x, d = 0) => x === null || x === undefined || !isFinite(x) ? '—' : nf(d).format(x);
export const kctx = c => c >= 1048576 ? c / 1048576 + 'M' : c >= 1024 ? Math.round(c / 1024) + 'K' : String(c);
/** Оценка: точнее десяти процентов она не бывает, поэтому крупные числа округляем. */
export const about = t => !t || !isFinite(t) ? '—' : t >= 100 ? num(Math.round(t / 10) * 10) : t >= 10 ? num(t) : num(t, 1);
export function left(s) { if (!isFinite(s) || s <= 0) return ''; if (s < 90) return Math.ceil(s) + ' с'; const m = Math.round(s / 60); return m < 90 ? m + ' мин' : num(m / 60, 1) + ' ч'; }
export const clock = s => s < 60 ? s + ' с' : s < 3600 ? Math.floor(s / 60) + ' мин' : Math.floor(s / 3600) + ' ч ' + Math.floor(s % 3600 / 60) + ' мин';

export const Bar = ({ v, tone, label }) => html`<div class=${'bar ' + (tone ?? (v > 93 ? 'bad' : v > 82 ? 'warn' : ''))} role="progressbar" aria-label=${label} aria-valuenow=${Math.round(v || 0)} aria-valuemin="0" aria-valuemax="100"><i style=${{ width: Math.max(0, Math.min(100, v || 0)) + '%' }}></i></div>`;
export const Seg = ({ value, options, onChange }) => html`<div class="seg" role="group">${options.map(([id, t]) => html`<button key=${id} aria-pressed=${value === id} onClick=${() => onChange(id)}>${t}</button>`)}</div>`;
export const Sw = ({ on, label, onChange }) => html`<button class="sw" role="switch" aria-checked=${!!on} aria-label=${label} onClick=${() => onChange(!on)}></button>`;
export function Spark({ data, data2, max = 100, label }) {
  const v = data.map(x => x ?? null), n = Math.max(v.length - 1, 1), y = x => 42 - Math.min(1, (x ?? 0) / (max || 1)) * 38;
  if (!v.some(x => x !== null)) return html`<svg class="spark" role="img" aria-label=${label + ': нет данных'}></svg>`;
  const line = v.map((x, i) => `${(i / n * 200).toFixed(1)},${y(x).toFixed(1)}`).join(' ');
  return html`<svg class="spark" viewBox="0 0 200 44" preserveAspectRatio="none" role="img" aria-label=${label}><polygon points=${`0,44 ${line} 200,44`} fill="var(--accent)" opacity=".16"/><polyline points=${line} fill="none" stroke="var(--accent)" stroke-width="1.6" vector-effect="non-scaling-stroke"/>${data2 && html`<polyline points=${data2.map((x, i) => `${(i / n * 200).toFixed(1)},${(42 - Math.min(1, (x ?? 0) / (Math.max(...data2.map(z => z ?? 0)) || 1)) * 38).toFixed(1)}`).join(' ')} fill="none" stroke="var(--muted)" stroke-width="1.2" stroke-dasharray="3 3" vector-effect="non-scaling-stroke"/>`}</svg>`;
}
export const Gauge = ({ v, top, sub }) => {
  const r = 52, c = 2 * Math.PI * r, arc = c * .75, p = Math.max(0, Math.min(100, v)) / 100;
  return html`<svg class="gauge" viewBox="0 0 128 128" role="img" aria-label=${top + ' ' + sub}><g transform="rotate(135 64 64)" fill="none" stroke-width="10" stroke-linecap="round"><circle cx="64" cy="64" r=${r} stroke="var(--line)" stroke-dasharray=${`${arc} ${c}`}/>${p > 0 && html`<circle cx="64" cy="64" r=${r} stroke="var(--accent)" stroke-dasharray=${`${arc * p} ${c}`}/>`}</g><text x="64" y="66" text-anchor="middle" font-size="22" font-weight="700" fill="var(--ink)">${top}</text><text x="64" y="85" text-anchor="middle" font-size="11" fill="var(--muted)">${sub}</text></svg>`;
};
/** Крутится, пока идёт работа. */
export const Spin = () => html`<span class="spin" aria-hidden="true"></span>`;
/** Раздел ещё не знает, что показать: видно, что работа идёт, и где что появится. */
export const Wait = ({ t, rows = 3 }) => html`<div class="card col" role="status"><div class="row"><${Spin}/><b>${t}</b></div>${Array.from({ length: rows }, (_, i) => html`<div key=${i} class="bone" style=${{ width: 92 - i * 17 + '%' }}></div>`)}</div>`;
let failed = e => console.warn(e);
export const onFail = f => { failed = f; };
export const fail = e => failed(e);
/** Выбор папки или файла системным окном. Отказ — null, ошибка — словами. */
export const pick = cmd => shell(cmd).catch(e => { failed(e); return null; });

/** Последние ответы ядра: раздел открывается сразу с ними, а свежие подменяют их через миг. */
const cache = {};
const keep = (k, x) => { const t = JSON.stringify(x), same = cache[k]?.t === t; if (!same) cache[k] = { t, x }; return cache[k].x; };
export const fetchAll = async list => { for (const c of list) if (!cache[c + '{}']) try { keep(c + '{}', await call(c)); } catch (e) { console.warn(c, e); } };
/** Разовый запрос с памятью: [ответ, обновить]. */
export function useOnce(cmd, deps) {
  const [v, set] = useState(cache[cmd + '{}']?.x ?? null), load = useCallback(() => call(cmd).then(x => set(keep(cmd + '{}', x))).catch(e => failed(e)), [cmd]);
  useEffect(() => { load(); }, deps);
  return [v, load, x => set(keep(cmd + '{}', x))];
}
/** Опрос ядра: чаще, пока что-то происходит. Не изменилось — окно не перерисовывается. */
export function usePoll(cmd, ms, args) {
  const key = JSON.stringify(args ?? {}), [v, put] = useState(cache[cmd + key]?.x ?? null), set = useCallback(x => put(keep(cmd + key, x)), [cmd, key]);
  useEffect(() => {
    let live = true, timer, busy = false, again = false;
    const go = async () => {
      if (busy) { again = true; return; }
      busy = true; clearTimeout(timer);
      try { if (!document.hidden || cmd === 'state') { const x = await call(cmd, JSON.parse(key)); if (live) set(x); } } catch (e) { console.warn(cmd, e); }
      busy = false; if (!live) return;
      timer = setTimeout(go, again ? 60 : ms); again = false;
    };
    go(); const off = cmd === 'state' || cmd === 'models' ? listen('changed', () => { if (cmd === 'state') go(); }) : null;
    const vis = () => !document.hidden && go(); document.addEventListener('visibilitychange', vis);
    return () => { live = false; clearTimeout(timer); document.removeEventListener('visibilitychange', vis); off?.then(f => f()); };
  }, [cmd, key, ms]);
  return [v, set];
}
/** Вид окошка с ответом: ink и paper — цвета или пусто, ia и pa — непрозрачность в процентах. Когда обложки почти нет, буквы держит ореол противоположной яркости. */
export function captionLook({ ink, paper, ia, pa }) {
  const n = ink ? parseInt(ink.slice(1), 16) : 0, bright = (n >> 16) * .3 + (n >> 8 & 255) * .59 + (n & 255) * .11 > 128;
  return { class: 'caption' + (pa < 45 ? ' thin' : ''), style: { '--ink-own': ink || 'var(--ink)', '--paper-own': paper || 'var(--surface)', '--ink-a': ia + '%', '--paper-a': pa + '%', '--halo': ink ? (bright ? 'rgba(0,0,0,.75)' : 'rgba(255,255,255,.8)') : 'var(--surface)' } };
}
const dark = matchMedia('(prefers-color-scheme: dark)');
export function useTheme(theme) { useEffect(() => { const f = () => { const on = theme === 'dark' || (theme !== 'light' && dark.matches); document.documentElement.dataset.theme = on ? 'dark' : 'light'; shell('tint', { dark: on }); }; f(); dark.addEventListener('change', f); return () => dark.removeEventListener('change', f); }, [theme]); }
