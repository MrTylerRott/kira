// Снимки окна для раздела «Помощь» (kira-dev serve … demo): PW=папка_с_playwright-core node help_shots.mjs АДРЕС ПАПКА [en]
// en — снимки английского окна для help/en: надписи ищем через ту же таблицу перевода.
// FONT=файл.ttf — шрифт, похожий на Segoe UI: на Linux его нет, и подписи выглядели бы не как в Windows.
import { createRequire } from 'node:module'; import { readFileSync } from 'node:fs';
const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
const [, , url, out, lang = 'ru'] = process.argv, call = (cmd, args = {}) => fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) }).then(r => r.json()).then(v => v.ok);
await call('set', { key: 'ui_lang', value: lang }); const words = new Map(await call('words')), t = x => words.get(x) ?? x;
const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', args: ['--no-sandbox', '--disable-gpu'] });
const p = await b.newPage({ viewport: { width: 1180, height: 860 }, deviceScaleFactor: 1.5, locale: 'ru-RU', colorScheme: 'light' });
if (process.env.FONT) { await p.route('**/shot.ttf', r => r.fulfill({ body: readFileSync(process.env.FONT), contentType: 'font/ttf' })); await p.addInitScript(() => addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = '@font-face{font-family:"Segoe UI";src:url(/shot.ttf);font-weight:300 800}'; document.head.append(s); })); }
let groq = false; // пример подключённого поставщика: настоящий ключ для картинки не нужен
await p.route('**/call', async r => {
  const { cmd } = JSON.parse(r.request().postData()); if (!groq || !['providers', 'choices'].includes(cmd)) return r.continue();
  const a = await r.fetch(), v = await a.json();
  if (cmd === 'providers') v.ok.on = [{ id: 'groq', name: 'Groq', url: 'https://api.groq.com/openai/v1', model: 'openai/gpt-oss-20b', models: ['openai/gpt-oss-120b', 'openai/gpt-oss-20b', 'qwen/qwen3.8-27b'] }];
  else { const c = [{ id: 'cli:claude-haiku-5-5', name: 'Claude Haiku 5.5 по подписке' }, { id: 'cli:claude-opus-5-6', name: 'Claude Opus 5.6 по подписке' }]; v.ok.easy.unshift(c[0]); v.ok.hard.unshift(c[1]); v.ok.easy_now = c[0].id; v.ok.hard_now = c[1].id; }
  return r.fulfill({ response: a, json: v });
});
const shot = async (l, n) => { await l.scrollIntoViewIfNeeded(); await p.mouse.move(2, 2); await p.waitForTimeout(350); await l.screenshot({ path: `${out}/kira-${n}.png` }); console.log(n); };
const nav = async x => { await p.locator(`.nav[title="${t(x)}"]`).click(); await p.waitForTimeout(500); }, tab = async x => { await p.locator('.seg button').filter({ hasText: typeof x === 'string' ? t(x) : x }).first().click(); await p.waitForTimeout(500); };
const card = x => p.locator('.card', { has: p.getByRole('heading', { name: t(x), exact: true }) }).first();
await call('guard_first', { on: false }).catch(() => {}); await p.goto(url); await p.locator('.nav').first().waitFor(); await p.waitForTimeout(1500);
await nav('Модели'); await p.locator('.picks').waitFor(); await shot(card('Что потянет этот компьютер'), 'shop');
await tab(/^(На компьютере|On this computer)/); { const m = p.locator('.m', { hasText: 'Qwen3.5-4B' }).first(); await m.locator('.top').click(); await p.waitForTimeout(700); await shot(m, 'have'); }
await p.evaluate(own => document.querySelectorAll('.path').forEach((x, i) => x.textContent = [own, 'D:\\LM Studio\\models'][i] ?? x.textContent), lang === 'en' ? 'D:\\Kira\\Models' : 'D:\\Кира\\Модели'); await shot(card('Папки с моделями'), 'folder');
await tab('Скачать'); const find = card('Найти другую модель'); await find.locator('input').fill('gemma 4'); await find.getByRole('button', { name: t('Найти') }).click(); await find.locator('table').waitFor({ timeout: 40000 }).catch(() => console.log('поиск не ответил')); await p.evaluate(() => document.querySelectorAll('.card table tbody tr:nth-child(n+7)').forEach(x => x.remove())); await shot(find, 'hub');
await tab('Через интернет'); const form = p.locator('.link-add'), one = p.locator('.card', { has: form }).first();
for (const id of ['claude', 'openai', 'gemini', 'openrouter', 'deepseek', 'xai', 'mistral', 'groq', 'zai']) { await form.locator('select').selectOption(id); await shot(one, id); }
for (const [n, a] of [['lmstudio', 'http://127.0.0.1:1234/v1'], ['ollama', 'http://127.0.0.1:11434/v1'], ['own', 'http://192.168.1.20:8000/v1']]) { await form.locator('select').selectOption('own'); await form.locator('input[type=text]').fill(a); await shot(one, n); }
groq = true; await p.goto(url); await p.locator('.nav').first().waitFor(); await p.waitForTimeout(1500);
await nav('Модели'); await tab('Через интернет'); await p.waitForTimeout(800); await shot(one, 'on');
await nav('Настройки'); await p.waitForTimeout(800); const row = x => p.locator('.set', { has: p.getByLabel(t(x), { exact: true }) }).first(); await row('Трудные задачи').scrollIntoViewIfNeeded(); await p.waitForTimeout(400); const box = await row('Голосовые команды').boundingBox(), two = await row('Трудные задачи').boundingBox();
await p.screenshot({ path: `${out}/kira-roles.png`, clip: { x: box.x - 16, y: box.y - 6, width: box.width + 32, height: two.y + two.height - box.y + 12 } }); console.log('roles');
await shot(p.locator('.group', { has: p.getByRole('heading', { name: t('Модели по подписке'), exact: true }) }), 'subs');
// Усилие и Fast: нужна подставная подписка (KIRA_CHATGPT=адрес tools/fake_chatgpt.mjs)
groq = false; if ((await call('subs')).chatgpt.state !== 'in') { await call('sub_login', { who: 'chatgpt' }); await fetch(await (await fetch(url + '/opened')).text()); } for (let i = 0; i < 60 && (await call('subs')).chatgpt.state !== 'in'; i++) await p.waitForTimeout(250); await call('set', { key: 'easy', value: 'cli:codex/gpt-6.2-sol' }); await call('set', { key: 'hard', value: 'think' });
await p.goto(url); await p.locator('.nav').first().waitFor(); await nav('Настройки'); const last = p.locator('.set', { has: p.getByLabel(t('Усилие: трудные задачи'), { exact: true }) }).first(); await last.waitFor(); await last.scrollIntoViewIfNeeded(); await p.waitForTimeout(500);
{ const a = await row('Голосовые команды').boundingBox(), z = await last.boundingBox(); await p.screenshot({ path: `${out}/kira-effort.png`, clip: { x: a.x - 16, y: a.y - 6, width: a.width + 32, height: z.y + z.height - a.y + 12 } }); console.log('effort'); }
await b.close();
