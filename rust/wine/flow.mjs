// Проверка живой программы под Wine: окна через CDP, мышь и звук настоящие. node flow.mjs ПАПКА_СНИМКОВ
import { createRequire } from 'node:module';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
const { chromium } = createRequire((process.env.PW ?? '/tmp/strata-ui/app/host') + '/x.js')('playwright-core');
const out = process.argv[2], bad = [], nap = ms => new Promise(r => setTimeout(r, ms));
const ok = (c, t) => { console.log(c ? 'ДА ' : 'НЕТ', t); if (!c) bad.push(t); };
const sh = (...a) => execFileSync('docker', ['exec', '-e', 'DISPLAY=:9', '-e', 'XDG_RUNTIME_DIR=/tmp/xdg', '-e', 'HOME=/tmp', 'kira-wine', 'bash', '-c', a.join(' ')], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const until = async (f, s) => { for (let i = 0; i < s * 10; i++) { const v = await f(); if (v) return v; await nap(100); } return null; };
const shot = n => sh(`import -window root /out/${n}.png`);
try {
  if (!await until(() => fs.existsSync(out + '/ready'), 1100)) throw new Error('программа не запустилась');
  const b = await chromium.connectOverCDP('http://127.0.0.1:9333'), pages = () => b.contexts().flatMap(c => c.pages());
  const page = n => pages().find(p => p.url().includes(n));
  const main = page('index.html') ?? pages().find(p => !/orb|ask/.test(p.url())), orb = page('orb.html');
  ok(main && orb && page('ask.html'), 'окна: ' + pages().map(p => p.url()).join(' '));
  const call = (cmd, args = {}) => main.evaluate(([c, a]) => window.__TAURI__.core.invoke('call', { cmd: c, args: a }), [cmd, args]);
  const mode = async () => (await call('orb')).mode, seen = () => main.evaluate(() => window.__TAURI__.core.invoke('orb_seen'));
  const at = async () => orb.evaluate(() => ({ x: screenX, y: screenY, n: innerWidth, k: devicePixelRatio, gl: !!document.createElement('canvas').getContext('webgl') }));
  /** Насколько картинка кружка меняется за треть секунды, от 0 до 1; четыре замера. */
  const motion = async n => { const r = await at(), c = `import -window root -crop ${r.n}x${r.n}+${r.x}+${r.y} +repage`; const v = []; for (let i = 0; i < 4; i++) v.push(+sh(`${c} /tmp/a.png; sleep 0.3; ${c} /tmp/b.png; cp /tmp/b.png /out/orb-${n}.png; compare -metric RMSE /tmp/a.png /tmp/b.png null: 2>&1 | sed 's/.*(\\(.*\\))/\\1/'`)); return v.reduce((a, x) => a + x, 0) / 4; };
  let r = await at(); console.log('кружок', JSON.stringify(r));
  ok(r.n === 152 && await seen(), 'кружок на экране, размер ' + r.n);
  ok(await until(async () => await mode() === 'idle', 30), 'ждёт имени: ' + await mode());
  await nap(1500); const m = { idle: await motion('idle') }; shot('w1-idle');
  // вопрос голосом: думает, отвечает; звук колонок пишется, чтобы сравнить с движением
  const rec = spawn('docker', ['exec', '-e', 'XDG_RUNTIME_DIR=/tmp/xdg', '-e', 'HOME=/tmp', 'kira-wine', 'parec', '-d', 'out.monitor', '--rate=8000', '--channels=1', '--format=s16le', '--latency-msec=20'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const heard = []; rec.stdout.on('data', d => heard.push([Date.now(), d]));
  sh('paplay -d mic /wav/planets.wav'); ok(await until(async () => await mode() === 'think', 30), 'после вопроса думает');
  m.think = await motion('think'); shot('w2-think');
  ok(await until(async () => await mode() === 'speak', 240), 'отвечает голосом');
  const track = main.evaluate(async () => { const v = []; const t0 = Date.now(); for (;;) { const s = await window.__TAURI__.core.invoke('call', { cmd: 'orb', args: {} }); if (s.mode !== 'speak' || Date.now() - t0 > 12000) return v; v.push([Date.now(), s.level[0]]); await new Promise(r => setTimeout(r, 20)); } });
  m.speak = await motion('speak'); shot('w3-speak'); const levels = await track; rec.kill();
  const loud = []; for (const [t, d] of heard) { let s = 0; const n = d.length >> 1; for (let i = 0; i < n; i++) s += d.readInt16LE(i * 2) ** 2; loud.push([t, Math.sqrt(s / Math.max(1, n))]); }
  const get = t => { let v = 0; for (const x of loud) { if (x[0] > t) break; v = x[1]; } return v; };
  const corr = lag => { const x = levels.map(l => l[1]), y = levels.map(l => get(l[0] + lag)), a = x.reduce((p, c) => p + c, 0) / x.length, c = y.reduce((p, q) => p + q, 0) / y.length; let n = 0, u = 0, v = 0; x.forEach((_, i) => { n += (x[i] - a) * (y[i] - c); u += (x[i] - a) ** 2; v += (y[i] - c) ** 2; }); return n / Math.sqrt(u * v || 1); };
  const best = Array.from({ length: 41 }, (_, i) => (i - 10) * 20).map(l => [l, corr(l)]).sort((p, q) => q[1] - p[1])[0] ?? [0, 0];
  ok(levels.length > 30 && best[1] > .6, `движение совпадает со звуком колонок: корреляция ${best[1].toFixed(2)} при сдвиге ${best[0]} мс, замеров ${levels.length}`);
  ok(await until(async () => ['listen', 'idle'].includes(await mode()), 60), 'после ответа снова слушает: ' + await mode()); await until(async () => await mode() === 'idle', 40);
  // щелчки по кружку настоящей мышью
  r = await at(); const cx = r.x + r.n / 2, cy = r.y + r.n / 2;
  sh(`xdotool mousemove ${cx} ${cy} click 1`); ok(await until(async () => await mode() === 'listen', 5), 'щелчок: слушает без имени');
  await until(async () => await mode() === 'idle', 40);
  await call('mute', { on: true }); await nap(4000); ok(await mode() === 'off', 'микрофон выключен'); m.off = await motion('off'); shot('w4-off');
  sh(`xdotool mousemove ${cx} ${cy} click 1`); ok(await until(async () => await mode() !== 'off', 5), 'щелчок по погасшему включает');
  console.log('движение', JSON.stringify(m)); ok(m.off < 1e-4, 'погасший стоит'); ok(m.idle > m.off && m.think > m.idle * 4, `думает заметно быстрее покоя: в ${(m.think / m.idle).toFixed(1)} раза`); ok(m.speak > m.idle * 2, 'говорит живее покоя');
  sh(`xdotool mousemove ${cx} ${cy} click 3`); await nap(900); shot('w5-menu'); sh('xdotool key Escape'); await nap(400);
  // перетаскивание
  sh(`xdotool mousemove ${cx} ${cy} mousedown 1 mousemove_relative --sync -- -20 -20 sleep 0.4 mousemove_relative --sync -- -200 -150 sleep 0.4 mouseup 1`); await nap(1800); const r2 = await at();
  const toml = () => sh('cat /tmp/wp/drive_c/users/root/AppData/Local/Assistant/settings.toml'); ok(r2.x < r.x - 80, `перетащен: ${r.x},${r.y} -> ${r2.x},${r2.y}`); ok(/orb_at = \[\s*\d+/.test(toml()), 'место записано: ' + toml().split('\n').find(l => l.startsWith('orb_at')));
  // виды: плитки в настройках
  await main.evaluate(() => { location.hash = 'settings'; }); await nap(2500); await main.locator('[aria-label="Кружок на экране"]').scrollIntoViewIfNeeded(); shot('w6-settings');
  for (const [t, v, bg] of [['Тёмное', 'dark', 'rgb(22, 22, 23)'], ['Светлое', 'light', 'rgb(245, 245, 247)']]) { await main.getByRole('radio', { name: t }).click(); await nap(1200); const c = await main.evaluate(() => getComputedStyle(document.body).backgroundColor); ok(c === bg && toml().includes(`theme = "${v}"`), `оформление «${t}»: ${c}, записано`); shot('w6-' + v); }
  const kind = async i => { await main.locator('[aria-label="Кружок на экране"] .tile').nth(i).click(); await nap(900); };
  await kind(1); ok(await seen(), 'режим «прятать»: сначала виден'); sh('xdotool mousemove 260 60 click 1'); ok(await until(async () => !await seen(), 3), 'щелчок по другому окну прячет'); shot('w7-hidden');
  sh('paplay -d mic /wav/time.wav'); ok(await until(seen, 20), 'позвали: вернулся'); shot('w8-back'); await until(async () => await mode() === 'idle', 60);
  await kind(2); ok(!await seen(), 'только значок: кружка нет'); await kind(0); ok(await seen(), 'поверх всех: кружок есть'); sh('xdotool mousemove 260 60 click 1'); await nap(600); ok(await seen(), 'поверх всех: щелчок не прячет');
  await main.locator('.seg button', { hasText: 'Большой' }).click(); await nap(900); r = await at(); ok(r.n === 220, 'большой: ' + r.n); shot('w9-large');
  // вопрос рядом с кружком: главное окно спрятано
  await main.evaluate(() => { location.hash = 'kira'; }); await main.evaluate(() => window.__TAURI__.core.invoke('call', { cmd: 'command', args: { text: 'выключи компьютер' } })); await until(async () => (await call('orb')).ask, 20); await nap(900); shot('w10-ask');
  ok((await call('orb')).ask, 'спрашивает разрешения: ' + (await call('orb')).ask); await call('reply', { yes: false }); ok(await until(async () => !(await call('orb')).ask, 5), '«нет» принято');
  // возможности по желанию: диктовка, выделенный текст, отмена, окно
  const extra = id => call('extra', { id, on: true }), log = () => sh('cat /tmp/wp/drive_c/users/root/AppData/Local/Assistant/log.txt'), said = async () => (await call('state')).shown.lines.map(l => l.text);
  const ask = async (t, s = 240) => { const n = (await said()).length; await call('command', { text: t }); return await until(async () => { const l = await said(); return !(await call('state')).busy && l.length > n + 1 && l.at(-1); }, s) ?? 'НЕТ ОТВЕТА'; };
  await main.evaluate(() => { location.hash = 'extras'; }); await nap(1500); shot('w12-extras'); for (const id of ['dictation', 'selection', 'undo', 'reminders', 'game']) await extra(id);
  await main.evaluate(() => window.__TAURI__.window.getCurrentWindow().hide()); spawn('docker', ['exec', '-e', 'DISPLAY=:9', '-e', 'WINEPREFIX=/tmp/wp', '-e', 'HOME=/tmp', '-e', 'LANG=C.UTF-8', '-e', 'LC_ALL=C.UTF-8', 'kira-wine', 'wine', 'notepad'], { stdio: 'ignore' }); await nap(5000);
  sh('paplay -d mic /wav/time.wav'); await until(async () => await mode() === 'speak', 30); await until(async () => await mode() === 'idle', 60);
  await call('dictation', { on: true }); ok(await until(async () => await mode() === 'listen', 5), 'диктовка: кружок слушает'); sh('paplay -d mic /wav/dictate.wav'); await nap(5000); sh('paplay -d mic /wav/para.wav'); await nap(4000); sh('paplay -d mic /wav/dictate.wav'); await nap(6000); shot('w13-dictation');
  sh('paplay -d mic /wav/enddict.wav'); ok(await until(async () => !(await call('state')).dictating, 15), 'диктовка закончена голосом'); console.log('   ', (await said()).slice(-3).join(' | '));
  const typed = (log().match(/действие user: type/g) ?? []).length; ok(typed >= 2, 'напечатано фраз: ' + typed);
  await ask('выдели всё'); const tr = await ask('переведи на английский'); shot('w14-translate'); const en = (await said()).at(-2); ok(/перевел|перевёл/i.test(tr) && /[a-z]{4}/i.test(en), `перевод выделенного: ${tr} | ${en}`);
  const back = await ask('верни как было'); shot('w15-undo'); ok(/верну/i.test(back), 'отмена: ' + back);
  await ask('разверни окно'); shot('w16-max'); const place = await ask('верни как было'); shot('w17-place'); ok(/верну/i.test(place), 'окно: ' + place);
  await ask('напомни через 3 секунды про чай'); ok(await until(async () => (await call('state')).notices.length, 10), 'напоминание пришло'); await nap(1200); shot('w18-notice'); const n1 = (await call('state')).notices[0]; if (n1) await call('notice', { id: n1.id });
  sh('pkill -f notepad.exe || true'); await main.evaluate(() => window.__TAURI__.core.invoke('show_main')); await nap(800);
  // защита подключений: дорога из настоящих вызовов Windows, имитации через рабочий код, остановка настоящим сочетанием клавиш
  const g = () => call('guard'), brief = async () => (await call('state')).guard; await main.evaluate(() => { location.hash = 'guard'; }); await main.locator('.guard-top').waitFor({ timeout: 20000 }); await nap(1500); shot('w19-guard');
  { const r = (await g()).roads; ok(r.v4?.face?.name && r.v4.addr, `защита видит дорогу: ${r.v4?.face?.name} (${r.v4?.face?.kind}), шлюз ${!!r.v4?.gate}, DNS ${r.dns.length}`); }
  await call('guard_set', { key: 'rules.blocked', value: ['CU'] }); await call('guard_turn', { on: true });
  await main.locator('.gtabs button', { hasText: 'Проверка защиты' }).click(); await main.getByRole('button', { name: 'Проверить всё' }).click(); ok(await until(async () => /Сработало 11 из 11/.test(await main.locator('.body').innerText()), 60), 'имитации: ' + (await main.locator('.body').innerText()).match(/Сработало[^\n]*/)?.[0]); shot('w20-diag');
  await main.locator('.gtabs button', { hasText: 'Расширенные' }).click(); await main.getByRole('button', { name: 'Задать', exact: true }).click(); await main.keyboard.press('Control+Alt+KeyS'); ok(await until(async () => (await g()).settings.key === 'Ctrl+Alt+KeyS', 5), 'сочетание записано');
  sh('xdotool key ctrl+alt+s'); ok(await until(async () => (await brief()).stop, 8), 'сочетание клавиш останавливает: ' + (await brief()).text); shot('w21-stop');
  sh('xdotool key ctrl+alt+s'); await nap(800); ok((await brief()).stop, 'второе нажатие не возобновляет'); await call('guard_stop_all', { on: false }); ok(!(await brief()).stop, 'возвращает человек'); await call('guard_turn', { on: false });
  for (const id of ['kira', 'models', 'monitor']) { await main.evaluate(x => { location.hash = x; }, id); await nap(2500); shot('w11-' + id); }
} catch (e) { ok(false, 'сценарий прерван: ' + (e.stack ?? e)); try { shot('w-error'); } catch {} }
console.log(bad.length ? 'ПРОВАЛЕНО: ' + bad.length : 'ВСЁ ПРОШЛО'); process.exit(bad.length ? 1 : 0);
