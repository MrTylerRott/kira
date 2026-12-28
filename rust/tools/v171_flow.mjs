// Версия 1.7.1 в живом окне (kira-dev serve): русский и английский голоса порознь, прежних нет.
// Настройки до запуска: format = 3, голос f3. PW=папка_с_playwright-core node v171_flow.mjs АДРЕС ПАПКА_СНИМКОВ
import { createRequire } from 'node:module'; const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
const [, , url, out] = process.argv, bad = [], ok = (c, t) => { console.log(c ? 'ДА ' : 'НЕТ', t); if (!c) bad.push(t); };
const call = async (cmd, args = {}) => { const v = await (await fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) })).json(); if (v.error !== undefined) throw v.error; return v.ok; };
const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', args: ['--no-sandbox', '--disable-gpu'] });
const p = await b.newPage({ viewport: { width: 1100, height: 900 } }), errors = []; p.on('pageerror', e => errors.push(String(e))); p.on('console', m => m.type() === 'error' && errors.push(m.text()));
try {
  await call('guard_first', { on: false }).catch(() => {});
  ok((await call('state')).cfg.voice === 'maria', 'после обновления вместо прежнего голоса: ' + (await call('state')).cfg.voice);
  for (const [lang, page, ru, en, sex, old] of [['ru', 'Настройки', 'Русский голос', 'Английский голос', /, (женский|мужской)(, (американский|британский))?$/, /прежн/i], ['en', 'Settings', 'Russian voice', 'English voice', /, (female|male)(, (American|British))?$/i, /\bold\b|[а-я]/i]]) {
    await call('set', { key: 'ui_lang', value: lang }); await p.goto(url); await p.locator('.nav').first().waitFor(); await p.locator('.nav', { hasText: page }).first().click();
    for (const name of [ru, en]) {
      const pick = p.getByLabel(name, { exact: true }).first(); await pick.waitFor({ timeout: 5000 }); await pick.scrollIntoViewIfNeeded();
      const all = (await pick.locator('option').allInnerTexts()).map(x => x.trim());
      ok(all.length === 8, `${lang}, «${name}»: ${all.length} — ${all.join(' | ')}`); ok(all.every(x => sex.test(x)), 'у каждого сказано, женский или мужской'); ok(!all.some(x => old.test(x)), 'прежних нет');
    }
    const pick = p.getByLabel(ru, { exact: true }).first(); await pick.selectOption({ index: 5 }); await p.waitForTimeout(400); ok((await call('state')).cfg.voice === 'pavel', 'выбран ' + (await call('state')).cfg.voice); await pick.selectOption({ index: 0 });
    await p.screenshot({ path: `${out}/voices-${lang}.png` });
  }
  ok(!errors.length, 'ошибок в окне нет ' + errors.join('; '));
} catch (e) { ok(false, String(e).slice(0, 600)); await p.screenshot({ path: `${out}/fail.png` }); }
await b.close(); console.log(bad.length ? 'НЕ ПРОШЛО: ' + bad.length : 'ВСЁ ПРОШЛО'); process.exit(bad.length ? 1 : 0);
