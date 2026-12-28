// Версия 1.8.0 в живом окне (kira-dev serve): разрешение на управление, предупреждение с самой командой, «Сделала не то».
// Настройки до запуска: [model] url = "http://127.0.0.1:8129/v1", light = "off", hard = "off". PW=папка_с_playwright-core node v18_flow.mjs АДРЕС ПАПКА_СНИМКОВ
import { createRequire } from 'node:module'; const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
import http from 'node:http'; import { mkdirSync } from 'node:fs';
const [url, out] = process.argv.slice(2), bad = []; mkdirSync(out, { recursive: true });
const ok = (v, t) => { console.log((v ? 'ДА  ' : 'НЕТ ') + t); if (!v) bad.push(t); }, nap = ms => new Promise(r => setTimeout(r, ms));
const SCRIPT = 'Remove-Item "$env:USERPROFILE\\Desktop\\Старое" -Recurse';
// Модель из двух реплик: сначала команда, потом ответ.
let n = 0; const model = http.createServer((q, r) => { let b = ''; q.on('data', x => b += x).on('end', () => { if (q.method === 'GET') return r.end(JSON.stringify({ data: [{ id: 'test' }] })); const t = n++ % 2 ? 'done "Папка удалена."' : b.includes('get rid of') ? `run admin "delete the folder Old" ${SCRIPT}` : `run "Удалить папку «Старое» с рабочего стола" ${SCRIPT}`; r.end(`data: ${JSON.stringify({ choices: [{ delta: { content: t } }] })}\n\ndata: [DONE]\n\n`); }); }).listen(8129, '127.0.0.1');
const call = async (cmd, args = {}) => { const v = await (await fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) })).json(); if (v.error !== undefined) throw v.error; return v.ok; };
const until = async (f, t) => { for (let i = 0; i < 60; i++) { if (await f()) return ok(true, t); await nap(200); } ok(false, t); };
const b = await chromium.launch({ channel: 'chrome' }), p = await b.newPage({ viewport: { width: 1180, height: 820 } }), errors = []; p.on('pageerror', e => errors.push(String(e))); p.on('console', m => m.type() === 'error' && errors.push(m.text()));
const float = await b.newPage({ viewport: { width: 320, height: 310 } }); float.on('pageerror', e => errors.push(String(e)));
try {
  await call('set', { key: 'speak', value: false }).catch(() => {}); await call('set', { key: 'ui_lang', value: 'ru' });
  await p.goto(url); await p.locator('.nav').first().waitFor(); await float.goto(url + '/ask.html');
  const say = t => call('command', { text: t }), box = p.locator('.askbox[role=alertdialog]'), text = () => box.innerText().catch(() => '');
  await say('выключи брандмауэр');
  await until(async () => /управлять компьютером/.test(await text()), 'первый раз спрашивает разрешение управлять компьютером'); await p.screenshot({ path: `${out}/1-allow.png` });
  await box.getByRole('button', { name: 'Да' }).click(); await until(async () => /без брандмауэра/.test(await text()), 'потом предупреждает о риске'); await p.screenshot({ path: `${out}/2-risk.png` });
  await box.getByRole('button', { name: 'Да' }).click(); await until(async () => /Брандмауэр выключен/.test(await p.locator('.talk').innerText()), 'брандмауэр выключен');
  await say('удали папку старое с рабочего стола');
  await until(async () => (await box.locator('code').innerText().catch(() => '')) === SCRIPT, 'команда видна целиком'); ok(/может удалить/.test(await text()), 'сказано, чем она грозит'); await p.screenshot({ path: `${out}/3-script.png` });
  await until(async () => (await float.locator('.ask code').innerText().catch(() => '')) === SCRIPT, 'и в маленьком окне рядом с кружком'); await float.screenshot({ path: `${out}/4-float.png` });
  const fits = await float.evaluate(() => { const a = document.querySelector('.ask'), r = [...a.querySelectorAll('button')].map(x => x.getBoundingClientRect().bottom); return Math.max(...r) <= innerHeight && a.scrollHeight <= a.clientHeight + 1 && a.querySelector('b').scrollHeight <= a.querySelector('b').clientHeight + 1; }); ok(fits, 'вопрос и кнопки в маленьком окне помещаются целиком');
  await box.getByRole('button', { name: 'Да' }).click(); await until(async () => /Папка удалена/.test(await p.locator('.talk').innerText()), 'ответ получен');
  const wrong = p.getByRole('button', { name: 'Сделала не то' }); await wrong.waitFor({ timeout: 5000 }); await p.screenshot({ path: `${out}/5-answer.png` }); await wrong.click();
  await until(async () => /Что нужно было сделать/.test(await p.locator('.talk').innerText()), 'ошибка записана, спрашивает, что было нужно'); ok(await wrong.count() === 0, 'кнопка больше не нужна и убрана');
  await p.locator('.nav', { hasText: 'Возможности' }).first().click(); await p.getByText('Неудачные просьбы: 1').waitFor({ timeout: 5000 }); ok(await p.locator('.x', { hasText: 'Управление компьютером' }).locator('input,[role=switch]').first().isChecked().catch(() => null) !== false, 'управление компьютером включено');
  await p.getByRole('button', { name: 'Показать', exact: true }).click(); const t = await p.locator('.misses').innerText(); ok(t.includes('удали папку старое') && t.includes('Remove-Item'), 'в записи просьба и команда'); await p.locator('.misses').scrollIntoViewIfNeeded(); await p.screenshot({ path: `${out}/6-misses.png` });
  await p.getByRole('button', { name: 'Удалить все' }).click(); await until(async () => await p.getByText('Неудачные просьбы').count() === 0, 'записи удалены');
  await call('set', { key: 'ui_lang', value: 'en' }); await p.goto(url); await p.locator('.nav', { hasText: 'Features' }).first().click(); await p.getByText('Computer control').waitFor({ timeout: 5000 }); await p.screenshot({ path: `${out}/7-en.png` });
  await say('get rid of the old folder on my desktop'); await p.locator('.nav').first().click(); await box.waitFor({ timeout: 8000 }); const q = await box.locator('b').innerText(); ok(/^careful: it may delete or overwrite data, it needs administrator rights\. Run: delete the folder Old\?$/i.test(q), 'вопрос по-английски: ' + q); await box.getByRole('button', { name: 'No' }).click();
  ok(!errors.length, 'ошибок в окне нет ' + errors.join('; '));
} catch (e) { ok(false, String(e).slice(0, 600)); await p.screenshot({ path: `${out}/fail.png` }); }
await b.close(); model.close(); console.log(bad.length ? 'НЕ ПРОШЛО: ' + bad.length : 'ВСЁ ПРОШЛО'); process.exit(bad.length ? 1 : 0);
