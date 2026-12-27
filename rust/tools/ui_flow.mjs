// Сквозная проверка окна на настоящем ядре и движке (kira-dev serve): PW=папка_с_playwright-core node ui_flow.mjs АДРЕС ПАПКА_СНИМКОВ
import { createRequire } from 'node:module';
const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
const [, , url, out] = process.argv, bad = [];
const ok = (c, t) => { console.log(c ? 'ДА ' : 'НЕТ', t); if (!c) bad.push(t); };
const call = async (cmd, args = {}) => { const v = await (await fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) })).json(); if (v.error !== undefined) throw v.error; return v.ok; };
const until = async (f, s) => { for (let i = 0; i < s * 5; i++) { const v = await f(); if (v) return v; await new Promise(r => setTimeout(r, 200)); } return null; };
const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', args: ['--no-sandbox', '--disable-gpu'] });
const p = await b.newPage({ viewport: { width: 1180, height: 800 }, locale: 'ru-RU' });
p.on('console', m => ['error', 'warning'].includes(m.type()) && ok(false, 'консоль: ' + m.text())); p.on('pageerror', e => ok(false, 'ошибка страницы: ' + e.message));
p.on('response', r => r.status() >= 400 && ok(false, r.status() + ' ' + r.url()));
const go = async id => { await p.evaluate(x => { location.hash = x; }, id); await p.waitForTimeout(1500); };
const shot = n => p.screenshot({ path: `${out}/${n}.png` });
try {
  await call('store', { path: '/home/dev/dl' });
  await p.goto(url + '/#models');
  const card = p.locator('.m', { hasText: 'Qwen3.5-2B-Q4_K_M' }).first();
  await card.waitFor({ timeout: 60000 });
  // контекст меняет оценку
  await card.locator('.top').focus(); await p.keyboard.press('Enter'); await p.waitForTimeout(500);
  const rows = card.locator('tbody tr'), n = await rows.count(); ok(n >= 4, `таблица контекстов раскрылась с клавиатуры, строк ${n}`);
  const mem = []; for (let i = 0; i < n; i++) mem.push(await rows.nth(i).innerText()); console.log(mem.join('\n'));
  const t0 = await card.locator('.xs').first().innerText(); await rows.nth(1).click(); await p.waitForTimeout(900);
  const t1 = await card.locator('.xs').first().innerText(); ok(t0 !== t1, `выбор контекста: «${t0}» → «${t1}»`); await shot('f1-contexts');
  // запуск
  await card.getByRole('button', { name: 'Запустить' }).click();
  const slot = await until(async () => (await call('state')).slots.find(x => x.path.includes('2B-Q4') && x.state === 'ready'), 120); ok(slot, 'модель запущена кнопкой, контекст ' + slot?.ctx);
  await p.waitForTimeout(1200); await shot('f2-running');
  // чат
  await go('chat'); await p.locator('textarea').fill('Ответь одним словом: столица Франции?'); await p.keyboard.press('Enter');
  const c = await until(async () => { const x = (await call('state')).chat; return !x.busy && x.log.length > 1 && x; }, 180); ok(c && /париж/i.test(c.log.at(-1).text), 'ответ чата: ' + c?.log.at(-1).text + ' · ' + JSON.stringify(c?.speed)); await p.waitForTimeout(900); await shot('f3-chat');
  await go('monitor'); await shot('f4-monitor');
  // остановка длинного ответа
  await go('chat'); await p.locator('textarea').fill('Напиши длинный рассказ о море.'); await p.keyboard.press('Enter');
  await until(async () => (await call('state')).chat.log.at(-1).text.length > 40, 60); await p.getByRole('button', { name: 'Остановить' }).click();
  ok(await until(async () => !(await call('state')).chat.busy, 10), 'ответ останавливается кнопкой');
  await go('models'); await card.getByRole('button', { name: 'Выгрузить' }).click();
  ok(await until(async () => !(await call('state')).slots.some(x => x.path.includes('2B-Q4')), 20), 'модель выгружена кнопкой');
  const seen = (await call('models')).locals.find(x => x.path.includes('2B-Q4')).plan.seen; ok(seen, 'замер сохранён: ' + JSON.stringify(seen));
  // скачивание
  const repo = 'unsloth/Qwen3.5-2B-GGUF', quant = 'Q8_0', job = async () => (await call('state')).jobs.filter(j => j.repo === repo && j.quant === quant).at(-1);
  await p.locator('.seg button', { hasText: 'Скачать' }).click(); await p.waitForTimeout(500);
  const shop = p.locator('.m', { hasText: 'Qwen3.5-2B' }).first(); await shop.locator('.top').click(); await shop.locator('button', { hasText: quant }).first().click(); await p.waitForTimeout(700); await shot('f5-shop');
  await shop.locator('.top .btn.on').click(); await go('downloads').catch(() => {});
  await until(async () => (await job())?.got > 50e6, 60); await p.getByRole('button', { name: 'Остановить' }).click({ timeout: 5000 }).catch(e => ok(false, 'пауза: ' + e.message.split('\n')[0]));
  await p.waitForTimeout(1500); const a = await job(); await p.waitForTimeout(1500); const a2 = await job(); ok(a.state === 'pause' && a.got === a2.got && a.got < a.size, `пауза на ${a.got} из ${a.size}`); await shot('f6-pause');
  await p.getByRole('button', { name: 'Продолжить' }).click(); await p.waitForTimeout(700); const r = await job(); ok(r.got >= a.got, 'продолжено с ' + r.got); await shot('f7-resume');
  const d = await until(async () => { const j = await job(); return ['done', 'fail'].includes(j.state) && j; }, 600); ok(d?.state === 'done', `скачано и сверено: ${d?.state} ${d?.why ?? ''}`); await p.waitForTimeout(900); await shot('f8-done');
  const have = await until(async () => (await call('models')).locals.find(x => x.path.includes('2B-Q8_0')), 20); ok(have, 'скачанная модель появилась в списке: ' + have?.path);
} catch (e) { ok(false, 'сценарий прерван: ' + (e.message ?? e)); await shot('f-error'); }
// все разделы: светлый, тёмный, узкий
for (const [tag, w, h, scheme] of [['light', 1180, 800, 'light'], ['dark', 1180, 800, 'dark'], ['narrow', 720, 800, 'light']]) {
  await p.setViewportSize({ width: w, height: h }); await p.emulateMedia({ colorScheme: scheme });
  for (const id of ['kira', 'chat', 'models', 'downloads', 'monitor', 'settings']) { await go(id);
    ok(!await p.evaluate(() => document.documentElement.scrollWidth > innerWidth || [...document.querySelectorAll('.body')].some(x => x.scrollWidth > x.clientWidth + 1)), `${tag} ${id}: влезает по ширине`); await shot(`${tag}-${id}`); }
}
await b.close(); console.log(bad.length ? 'ПРОВАЛЕНО: ' + bad.length : 'ВСЁ ПРОШЛО'); process.exit(bad.length ? 1 : 0);
