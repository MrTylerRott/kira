// Главное окно для страницы проекта (kira-dev serve … demo): PW=папка_с_playwright FONT=файл.ttf node readme_shots.mjs АДРЕС ПАПКА
// Разговор в окне — пример: просьбы из раздела «Что говорить», ответы короткие и такие, какие Кира даёт на деле.
import { createRequire } from 'node:module'; import { readFileSync } from 'node:fs';
const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
const [, , url, out] = process.argv, call = (cmd, args = {}) => fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) }).then(r => r.json()).then(v => v.ok);
const TALK = {
  en: [['me', 'Open the calculator'], ['kira', 'Calculator is open.'], ['me', 'Remind me in twenty minutes to take the pie out'], ['kira', 'I will remind you in 20 minutes: take the pie out.'], ['me', 'Why is the sky blue?'], ['kira', 'Sunlight is a mix of all colours. Air scatters the short blue waves much more than the long red ones, so blue light reaches you from every side of the sky, not only from the Sun.']],
  ru: [['me', 'Открой калькулятор'], ['kira', 'Открыла калькулятор.'], ['me', 'Напомни через двадцать минут достать пирог'], ['kira', 'Напомню через 20 минут: достать пирог.'], ['me', 'Почему небо голубое?'], ['kira', 'Солнечный свет состоит из всех цветов. Воздух рассеивает короткие синие волны намного сильнее, чем длинные красные, поэтому синий свет приходит со всех сторон неба, а не только от Солнца.']],
};
const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', args: ['--no-sandbox', '--disable-gpu'] });
for (const lang of ['en', 'ru']) {
  await call('set', { key: 'ui_lang', value: lang }); await call('guard_first', { on: false }).catch(() => {});
  const p = await b.newPage({ viewport: { width: 1180, height: 760 }, deviceScaleFactor: 1.5, locale: lang === 'en' ? 'en-US' : 'ru-RU', colorScheme: 'light' });
  if (process.env.FONT) { await p.route('**/shot.ttf', r => r.fulfill({ body: readFileSync(process.env.FONT), contentType: 'font/ttf' })); await p.addInitScript(() => addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = '@font-face{font-family:"Segoe UI";src:url(/shot.ttf);font-weight:300 800}'; document.head.append(s); })); }
  await p.route('**/call', async r => { if (JSON.parse(r.request().postData()).cmd !== 'state') return r.continue(); const a = await r.fetch(), v = await a.json(); v.ok.cli ??= { name: 'Claude Haiku 5.5', key: false, whose: 'Claude' }; v.ok.shown.offer = null; v.ok.shown.status = "Скажите «Кира»"; v.ok.shown.lines = TALK[lang].map(([who, text]) => ({ who, text })); await r.fulfill({ response: a, json: v }); });
  await p.goto(url); await p.locator('.line').last().waitFor(); await p.waitForTimeout(1500); await p.mouse.move(600, 2); await p.screenshot({ path: `${out}/kira-${lang}.png` }); await p.close(); console.log(lang);
}
await call('set', { key: 'ui_lang', value: 'ru' }); await b.close();
