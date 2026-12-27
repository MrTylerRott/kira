#!/usr/bin/env node
// Проверка раздела «Помощь» без сборки: node tools/guide_check.mjs. Код выхода 1, если что-то расходится.
// Картинки: каждая ссылка ведёт на файл, каждый файл в help/ и help/en/ где-то показан.
// Языки: те же инструкции, те же шаги с теми же снимками; в английском тексте нет русских букв. Mac: нет клавиш, файлов и названий Windows.
// Текст берём из самого guide.js, уже после замен для Mac: вместо окна подставлен пустой lib.js.
import { registerHooks } from 'node:module'; import { readdirSync } from 'node:fs';
const ui = new URL('../app/ui/', import.meta.url), bad = [], no = t => bad.push(t);
registerHooks({ resolve: (name, ctx, next) => name !== './lib.js' ? next(name, ctx) : { shortCircuit: true, url: 'data:text/javascript,' + encodeURIComponent(`const f = () => {}; export { f as html, f as useState, f as useEffect, f as useRef, f as useOnce, f as call, f as fail, f as I }; export const EN = ${/\?en-/.test(ctx.parentURL)};`) } });
const load = async (lang, os) => { Object.defineProperty(globalThis, 'navigator', { value: { platform: os === 'mac' ? 'MacIntel' : 'Win32' }, configurable: true }); return import(new URL(`guide.js?${lang}-${os}`, ui)); };
const all = {}; for (const l of ['ru', 'en']) for (const os of ['win', 'mac']) all[l + os] = await load(l, os);

/** Все строки записи: общие шаги тоже. */
const words = x => typeof x === 'string' ? [x] : x && typeof x === 'object' ? Object.values(x).flatMap(words) : [];
const texts = (m, g) => words({ ...g, steps: m.stepsOf(g) });
const WIN = /Windows|PowerShell|Ctrl|Win\+|\.exe|\.ps1|Пуск|Start menu|видеокарту от/, files = d => readdirSync(new URL(d, ui)).filter(f => f.endsWith('.webp'));

for (const l of ['ru', 'en']) {
  const m = all[l + 'win'], dir = m.pic(''), have = new Set(files(dir)), used = new Set();
  for (const g of m.GUIDE) for (const s of m.stepsOf(g)) {
    if (!s.t) no(`${l} ${g.id}: пустой шаг`);
    if (!s.img !== !s.alt) no(`${l} ${g.id}: снимок без подписи или подпись без снимка: ${s.img ?? s.alt}`);
    if (s.img) { used.add(s.img); if (!have.has(s.img)) no(`${l} ${g.id}: нет файла ${dir}${s.img}`); }
  }
  for (const f of have) if (!used.has(f)) no(`${l}: снимок нигде не показан: ${dir}${f}`);
  console.log(`${l}: инструкций ${m.GUIDE.length}, снимков показано ${used.size}, файлов ${have.size}`);
  for (const os of ['win', 'mac']) for (const g of all[l + os].GUIDE) for (const t of texts(all[l + os], g)) {
    if (/undefined|\[object|NaN/.test(t) || t.split('**').length % 2 === 0 || t.split('`').length % 2 === 0) no(`${l} ${os} ${g.id}: сломана разметка: ${t}`);
    if (l === 'en' && /[А-Яа-яЁё]/.test(t)) no(`en ${g.id}: русские буквы: ${t}`);
    if (os === 'mac' && WIN.test(t)) no(`${l} ${g.id}: на Mac осталось от Windows: ${t}`);
  }
}
const [ru, en] = [all.ruwin, all.enwin], ids = m => m.GUIDE.map(g => g.id).join(' ');
if (ids(ru) !== ids(en)) no(`инструкции разные: ${ids(ru)} / ${ids(en)}`);
const rows = []; for (const r of ru.GUIDE) {
  const e = en.GUIDE.find(g => g.id === r.id); if (!e) continue;
  const a = ru.stepsOf(r), b = en.stepsOf(e), count = k => [r[k]?.length ?? 0, e[k]?.length ?? 0]; rows.push(`${r.id} ${a.length}`);
  if (a.length !== b.length) no(`${r.id}: шагов ${a.length} по-русски и ${b.length} по-английски`);
  a.forEach((s, i) => { if (b[i] && s.img !== b[i].img) no(`${r.id}, шаг ${i + 1}: снимки разные: ${s.img} / ${b[i].img}`); });
  // Одни и те же кнопки сайта, адреса и модели: сравниваем то, что набрано латиницей в `…`.
  a.forEach((s, i) => { const code = t => (t?.match(/`[^`]+`/g) ?? []).sort().join(' '); if (b[i] && code(s.t) !== code(b[i].t)) no(`${r.id}, шаг ${i + 1}: разные адреса или клавиши: ${code(s.t)} / ${code(b[i].t)}`); });
  // Названия кнопок на сайте пишем как на сайте: в английском шаге они те же.
  a.forEach((s, i) => { for (const [, w] of s.t.matchAll(/\*\*([^*]+)\*\*/g)) if (b[i] && !/[А-Яа-яЁё]/.test(w) && !b[i].t.includes(w)) no(`${r.id}, шаг ${i + 1}: в английском нет «${w}»`); });
  for (const k of ['pick', 'trouble']) { const [x, y] = count(k); if (x !== y) no(`${r.id}: ${k} ${x} и ${y}`); }
  for (const k of ['kind', 'icon', 'free', 'checked', 'site', 'address', 'own']) if (r[k] !== e[k]) no(`${r.id}: ${k} разное: ${r[k]} / ${e[k]}`);
  if (!r.need !== !e.need) no(`${r.id}: цена и время только на одном языке`);
}
console.log('шагов: ' + rows.join(', '));
if (bad.length) { console.error(`ОШИБКИ, ${bad.length}:\n  ` + bad.join('\n  ')); process.exit(1); }
console.log('Помощь в порядке.');
