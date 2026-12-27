// Возможности по желанию в окне, на настоящем ядре и модели: PW=папка_с_playwright-core node extras_flow.mjs АДРЕС ПАПКА_СНИМКОВ ПАПКА_ДАННЫХ
import { createRequire } from 'node:module'; import fs from 'node:fs';
const { chromium } = createRequire(process.env.PW + '/x.js')('playwright-core');
const [, , url, out, home] = process.argv, bad = [];
const ok = (c, t) => { console.log(c ? 'ДА ' : 'НЕТ', t); if (!c) bad.push(t); };
const call = async (cmd, args = {}) => { const v = await (await fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) })).json(); if (v.error !== undefined) throw v.error; return v.ok; };
const until = async (f, s) => { for (let i = 0; i < s * 5; i++) { const v = await f(); if (v) return v; await new Promise(r => setTimeout(r, 200)); } return null; };
/** Сказать (написать) просьбу и дождаться ответа. */
const ask = async (t, s = 240) => { const n = (await call('state')).shown.lines.length; await call('command', { text: t }); const r = await until(async () => { const x = await call('state'); if (x.shown.ask) return { ask: x.shown.ask }; return !x.busy && x.shown.lines.length > n + 1 && { text: x.shown.lines.at(-1).text, files: x.shown.lines.at(-1).files }; }, s); console.log(`    «${t}» → ${r?.ask ? 'вопрос: ' + r.ask : r?.text}`); return r ?? {}; };
const toml = () => fs.readFileSync(home + '/settings.toml', 'utf8');
const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
const p = await b.newPage({ viewport: { width: 1180, height: 800 }, locale: 'ru-RU' });
p.on('console', m => ['error', 'warning'].includes(m.type()) && !/GPU stall|WebGL/.test(m.text()) && ok(false, 'консоль: ' + m.text())); p.on('pageerror', e => ok(false, 'ошибка страницы: ' + e.message));
let path = ''; p.on('dialog', d => d.accept(path));
const go = async id => { await p.evaluate(x => { location.hash = x; }, id); await p.waitForTimeout(900); }, shot = async n => { await p.waitForTimeout(500); await p.screenshot({ path: `${out}/${n}.png` }); };
const row = t => p.locator('section.x', { hasText: t }).first(), sw = t => row(t).getByRole('switch');
const top = async t => { await row(t).evaluate(e => e.scrollIntoView({ block: 'center' })); };
try {
  await p.goto(url + '/'); await p.getByText('Кира умеет больше').waitFor({ timeout: 20000 }); await shot('x0-home'); ok(true, 'на главном экране предлагается посмотреть возможности');
  await p.getByRole('button', { name: 'Посмотреть' }).click(); await p.locator('section.x').first().waitFor();
  ok(await p.locator('section.x').count() === 10, 'возможностей десять'); ok(await p.locator('section.x [aria-checked=true]').count() === 0, 'все выключены'); await shot('x1-all-off');
  await until(async () => (await call('state')).slots.some(s => s.state === 'ready'), 200);
  // память
  await sw('Память о вас').click(); await row('Память о вас').getByRole('textbox').fill('Рабочая папка на диске D'); await p.keyboard.press('Enter');
  ok(await until(async () => (await call('extras')).facts.length === 1, 5), 'память: запись добавлена в окне'); ok(/on = \["memory"\]/.test(toml()), 'включение записано в settings.toml');
  const m = await ask('На каком диске моя рабочая папка?'); ok(/диск\S* D|«D»/i.test(m.text ?? '') && !/не наш/i.test(m.text), 'модель учитывает память');
  // выключенное предлагается голосом
  const q = await ask('Каждый день в 18:30 напоминай про зарядку'); ok(/включить возможность «Напоминания/.test(q.ask ?? ''), 'выключенная возможность предлагается'); await go('kira'); await shot('x2-offer'); await call('reply', { yes: true });
  ok(await until(async () => (await call('extras')).reminders.length === 1, 8), 'после согласия просьба сразу выполнена');
  await ask('напомни через 4 секунды выключить плиту'); const n = await until(async () => (await call('state')).notices[0], 10); ok(/выключить плиту/.test(n?.text ?? ''), 'напоминание пришло: ' + n?.text); await p.waitForTimeout(800); await shot('x3-notice');
  const f = await b.newPage({ viewport: { width: 320, height: 148 }, locale: 'ru-RU' }); await f.goto(url + '/ask.html'); await f.waitForTimeout(1200); await f.screenshot({ path: out + '/x3-float.png' }); await f.getByRole('button', { name: 'Ещё 10 минут' }).click(); await f.close();
  ok(await until(async () => { const x = await call('state'); return !x.notices.length && (await call('extras')).reminders.length === 2; }, 6), 'кнопка «Ещё 10 минут» откладывает');
  // своя команда
  await go('extras'); await sw('Свои команды').click(); await row('Свои команды').getByRole('button', { name: 'Новая команда' }).click(); const e = row('Свои команды').locator('.edit');
  await e.getByPlaceholder('Начинаем работу').fill('Начинаем работу'); await e.getByRole('textbox', { name: 'Шаг 1' }).fill('открой калькулятор'); await e.getByRole('button', { name: 'Команда' }).click(); await e.getByRole('textbox', { name: 'Шаг 2' }).fill('поставь громкость 30');
  path = '/home/dev/docs'; await e.getByRole('button', { name: 'Папка' }).click(); await shot('x4-editor'); await e.getByRole('button', { name: 'Сохранить' }).click();
  ok(await until(async () => (await call('extras')).own[0]?.steps.length === 3, 5), 'своя команда из трёх шагов сохранена'); ok((await ask('начинаем работу')).text === 'Готово.', 'своя команда выполнена');
  // документы
  await sw('Вопросы по вашим файлам').click(); await row('Вопросы по вашим файлам').getByRole('button', { name: 'Добавить папку' }).click(); ok(await until(async () => (await call('extras')).docs.look.files === 3, 10), 'прочитано три файла'); await top('Вопросы по вашим файлам'); await shot('x5-docs');
  const d = await ask('Что в моих документах сказано про стоимость ремонта?'); ok(/380/.test(d.text) && d.files?.[0]?.endsWith('ремонт.txt'), 'ответ из документа с указанием файла');
  const d2 = await ask('Найди в моих файлах, во сколько поезд в Казань'); ok(/21[:.]40|21 час/.test(d2.text) && d2.files?.[0]?.endsWith('билеты.md'), 'ответ из другого документа');
  const d3 = await ask('Что в моих документах сказано про гарантию на машину?'); ok(!/на машину два года|гарантия на машину — два/i.test(d3.text), 'о машине не выдумывает'); await go('kira'); await shot('x6-answer');
  // выделенный текст
  await call('extra', { id: 'selection', on: true }); await call('extra', { id: 'undo', on: true });
  const s = await ask('переведи на английский'); const w = (await call('state')).shown.lines.at(-2).text; ok(s.text === 'Перевела.' && /friday/i.test(w) && /15:00|3 ?(:00)? ?p/i.test(w) && !/[а-я]/i.test(w), 'перевод: ' + w);
  await ask('сократи это'); const w2 = (await call('state')).shown.lines.at(-2).text; ok(/пятниц/i.test(w2) && /15/.test(w2), 'сокращение: ' + w2);
  await ask('ответь вежливо, что я приду'); const w3 = (await call('state')).shown.lines.at(-2).text; ok(/[а-я]{4}/i.test(w3) && w3.length > 15, 'ответ: ' + w3);
  const u = await ask('верни как было'); ok(/замена текста/.test(u.text), 'отмена последней замены');
  // зрение: сначала предлагает скачать, потом смотрит на снимок
  const st = await call('extras'); ok(st.sight.size === 675569344 && !st.sight.have, 'для Qwen3.5-4B известен файл зрения, 676 МБ');
  fs.symlinkSync('/light/sight/mmproj-Qwen3.5-4B-BF16.gguf', home + '/dl/VoiceHelper/mmproj-Qwen3.5-4B-Q4_K_M.gguf'); await call('extra', { id: 'sight', on: true });
  ok(await until(async () => (await call('extras')).sight.works, 200), 'модель перезапущена со зрением');
  const t0 = Date.now(), v = await ask('Что за ошибка на экране?', 600); ok(/мест|диск/i.test(v.text ?? '') && /350|освобод/i.test(v.text ?? ''), `ошибка на снимке прочитана за ${Math.round((Date.now() - t0) / 1000)} с (на процессоре)`);
  const plain = await ask('Сколько будет семь умножить на восемь?'); ok(/56|пятьдесят шесть/i.test(plain.text ?? ''), 'обычные просьбы со зрением работают');
  // игра
  await call('extra', { id: 'game', on: true }); await ask('включи игровой режим'); ok(await until(async () => !(await call('state')).slots.length, 20), 'в игре модель выгружена'); await p.waitForTimeout(900); await shot('x7-game');
  ok(/Идёт игра/.test((await ask('Какая столица Франции?')).text), 'просьба к модели в игре объяснена'); await ask('громкость 20'); await ask('верни модель'); ok(await until(async () => (await call('state')).slots.some(x => x.state === 'ready'), 200), 'после игры модель вернулась');
  // вид: всё включено, тёмное и узкое окно
  for (const id of ['dictation', 'owner']) await call('extra', { id, on: true });
  await go('extras'); for (const t of ['Память о вас', 'Напоминания', 'Узнавать мой голос', 'Отмена своих', 'Зрение', 'Игровой режим']) { const btn = row(t).locator('.link').first(); if (await btn.getAttribute('aria-expanded') !== 'true') await btn.click(); await top(t); await p.waitForTimeout(250); await shot('x8-' + ['Память о вас', 'Напоминания', 'Узнавать мой голос', 'Отмена своих', 'Зрение', 'Игровой режим'].indexOf(t)); }
  await call('set', { key: 'theme', value: 'dark' }); await top('Свои команды'); await p.waitForTimeout(900); await shot('x9-dark'); await p.setViewportSize({ width: 680, height: 760 }); await shot('x9-narrow');
  ok(await p.evaluate(() => { const x = document.querySelector('.body'); return x.scrollWidth <= x.clientWidth + 1; }), 'в узком окне влезает по ширине');
  // выключение стирает следы
  await call('extra', { id: 'files', on: false }); ok(!fs.existsSync(home + '/documents.idx'), 'выключенные «файлы» стирают указатель');
} catch (e) { ok(false, 'прервано: ' + (e.stack ?? e)); await shot('x-fail').catch(() => {}); }
await b.close(); console.log(bad.length ? `ОШИБОК ${bad.length}` : 'ВСЁ ДА'); process.exit(bad.length ? 1 : 0);
