import { live as liveOrb } from './orb.js';
import { Extras, Stress } from './extras.js';
import { Help, helpFor } from './guide.js';
import { Donate } from './donate.js';
import { GuardPage, Greet, Mark } from './guard.js';
import { html, render, useState, useEffect, useRef, call, shell, listen, usePoll, useTheme, tr, at, EN, captionLook, I, Bar, Seg, Sw, Spark, Gauge, Spin, Wait, pick, onFail, fetchAll, useOnce, gb, gib, mbs, num, kctx, about, left, clock, asking } from './lib.js';
import { UpdatePage, UpdateMark, Report } from './update.js';

let toastSet = () => {};
const say = t => toastSet(String(t));
onFail(say);
/** Команда с ошибкой в углу окна. */
const run = (cmd, args) => call(cmd, args).catch(e => { say(e); return undefined; });

/** Вопрос перед тем, чего не вернуть. Встроенный confirm() в программе не ждёт ответа и считается согласием, поэтому окошко своё. */
let askSet = () => {};
let openQuiz = null; // второй вопрос закрывает первый отказом: без ответа он висел бы вечно
const sure = (title, text, yes, danger) => new Promise(done => { openQuiz?.(false); const end = v => { if (openQuiz === end) openQuiz = null; done(v); }; openQuiz = end; askSet({ title, text, yes, danger, done: end }); });
function Sure({ q, close }) {
  const no = useRef(), end = v => { close(); q.done(v); };
  useEffect(() => { const was = document.activeElement; no.current.focus(); return () => was?.focus?.(); }, [q]);
  const key = e => { if (e.key === 'Escape') end(false); if (e.key === 'Tab') { e.preventDefault(); const b = [...e.currentTarget.querySelectorAll('button')]; b[(b.indexOf(document.activeElement) + 1) % b.length].focus(); } };
  return html`<div class="veil" onKeyDown=${key} onClick=${e => e.target === e.currentTarget && end(false)}><div class="sure" role="alertdialog" aria-modal="true" aria-labelledby="sure-t" aria-describedby="sure-d"><h2 id="sure-t">${q.title}</h2><p id="sure-d" class="muted">${q.text}</p><div class="row"><button class="btn" ref=${no} onClick=${() => end(false)}>Отмена</button><button class=${'btn ' + (q.danger ? 'del' : 'on')} onClick=${() => end(true)}>${q.yes}</button></div></div></div>`;
}

const MAC = navigator.platform.startsWith('Mac');
const WIN = navigator.platform.startsWith('Win');
const PLACE = { gpu: ['ok', 'На видеокарте'], mixed: ['warn', 'Карта и ОЗУ'], cpu: ['warn', 'На процессоре'], disk: ['bad', 'Не хватает памяти'] };
const Fit = ({ p }) => html`<span class=${'badge fit ' + PLACE[p.place][0]}>${PLACE[p.place][1]}</span>`;
const ROLE = { voice: ['mic', 'Голосовые команды'], chat: ['chat', 'Разговор и тексты'], code: ['bolt', 'Программы и трудные задачи'] };

/** Скорость: измеренная на этом компьютере или оценка. */
const Tps = ({ f }) => { const s = f.seen && f.seen.ctx === f.now.ctx ? f.seen : null;
  return html`<div class="tps"><div><b class="num">${s ? num(s.write, s.write < 10 ? 1 : 0) : '≈ ' + about(f.now.write)}</b></div><div class="xs muted">${s ? 'токенов/с, замер' : 'токенов/с'}</div></div>`; };

/** Что будет при каждом размере контекста. */
function Contexts({ f, ctx, onPick }) {
  return html`<div class="col"><div><span class="cap">Контекст</span><p class="sm muted">Сколько модель помнит из разговора. Чем больше, тем больше нужно памяти и тем медленнее ответ.</p></div>
  <table><thead><tr><th>Контекст</th><th class="num">Видеопамять</th><th class="num">ОЗУ</th><th class="num">Из них диалог</th><th class="num">Пустой диалог</th><th class="num">Полный диалог</th><th>Где работает</th></tr></thead><tbody>
  ${f.by.map(p => html`<tr key=${p.ctx} class=${'go ' + (p.ctx === ctx ? 'pick' : '')} tabindex="0" onClick=${() => onPick(p.ctx)} onKeyDown=${e => e.key === 'Enter' && onPick(p.ctx)}><td><b>${kctx(p.ctx)}</b>${p.ctx === f.best && html` <span class="badge ok">лучший</span>`}</td><td class="num">${p.vram ? gib(p.vram) + ' ГБ' : '—'}</td><td class="num">${gib(p.ram)} ГБ</td><td class="num">${gib(p.talk)} ГБ</td><td class="num">≈ ${about(p.write)} т/с</td><td class="num">≈ ${about(p.write_full)} т/с</td><td><${Fit} p=${p}/></td></tr>`)}
  </tbody></table>
  ${f.seen && html`<div class="sm muted">Замер на этом компьютере: контекст ${kctx(f.seen.ctx)}, занято ${num(f.seen.fill)} токенов — пишет ${num(f.seen.write, 1)}, читает ${num(f.seen.read)} токенов/с.</div>`}</div>`;
}

function useCtx(initial, args) { // выбранный контекст и оценка для него
  const [ctx, setCtx] = useState(initial), [f, setF] = useState(null);
  useEffect(() => { setCtx(initial); setF(null); }, [initial]);
  return [ctx, f, async c => { setCtx(c); const r = await run('plan', { ...args, ctx: c }); if (r) setF(r); }];
}

/** Строка-карточка раскрывается мышью, Enter и пробелом. */
const fold = (open, toggle) => ({ role: 'button', tabindex: 0, 'aria-expanded': !!open, onClick: toggle, onKeyDown: e => { if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); toggle(); } } });

function LocalModel({ m, slot, jobs, open, toggle }) {
  const [ctx, f, pick] = useCtx(m.ctx, { path: m.path }), plan = f ?? m.plan;
  const [hope, setHope] = useState(null), real = slot?.state; // нажали — показываем сразу, не дожидаясь ядра
  const [age, setAge] = useState(null), old = real === 'failed' && age !== null && slot.since >= age; // прежняя ошибка — ещё не ответ на новую попытку
  useEffect(() => { if (!hope) return; const done = hope === 'starting' ? !!real && !old : !real || real === 'failed'; if (done) { setHope(null); return; } const t = setTimeout(() => setHope(null), 20000); return () => clearTimeout(t); }, [hope, real, old]);
  const st = hope === 'starting' && (!real || old) ? 'starting' : hope === 'stopping' && real === 'ready' ? 'stopping' : real, busy = st === 'starting' || st === 'stopping', copy = jobs.find(j => j.quant === 'copy' && j.title === m.name && j.state !== 'done');
  const start = async () => { if (plan.now.place === 'disk' && !await sure('Памяти на эту модель не хватает', 'Она будет читаться с диска и отвечать очень медленно.', 'Всё равно запустить')) return; setAge(real === 'failed' ? slot.since : null); setHope('starting'); run('start', { path: m.path, ctx: m.light ? 8192 : ctx }).then(r => r === undefined && setHope(null)); };
  const stop = () => { setHope('stopping'); run('stop', { path: m.path }).then(r => r === undefined && setHope(null)); };
  const ready = async () => { if (await sure('Сделать исправленную копию?', `Этот файл сделан для Ollama, и движок его не открывает. Копия появится в той же папке и займёт ещё ${gb(m.size)}. Исходный файл останется на месте.`, 'Сделать копию')) run('prepare', { path: m.path }); };
  if (m.error) return html`<div class="m"><div class="top" style="cursor:default"><span class="dot bad"></span><div><div class="name">${m.name}</div><div class="xs muted">${m.error}</div></div></div></div>`;
  return html`<div class="m"><div class="top" ...${fold(open, toggle)}>
    <span class=${'dot ' + (st === 'ready' ? 'ok' : busy ? 'busy' : st === 'failed' ? 'bad' : '')}></span>
    <div style="min-width:0"><div class="name" title=${m.path}>${m.name}</div><div class="xs muted">${gb(m.size)} · ${num(m.params / 1e9, 1)} млрд параметров · контекст ${kctx(slot?.ctx ?? (m.light ? 8192 : ctx))}${m.light ? ' · голосовые команды' : ''}${st === 'ready' && slot.layers ? ` · слоёв на карте ${slot.layers[0]} из ${slot.layers[1]}` : ''}</div><div style="margin-top:5px"><${Fit} p=${plan.now}/></div>${st === 'failed' && html`<div class="xs err">${slot?.why}</div>`}${busy && html`<div class="load" role="status"><${Bar} v=${0} tone="wait" label=${st === 'starting' ? 'Загрузка модели' : 'Выгрузка модели'}/><span class="xs muted num">${st === 'starting' ? `Загружаю модель в ${plan.now.place === 'gpu' ? 'видеопамять' : 'память'}${slot?.since ? ' · ' + clock(slot.since) : ''}` : 'Выгружаю модель из памяти'}</span></div>`}${m.foreign && html`<div class="xs muted" style="margin-top:4px">Файл для Ollama: перед первым запуском нужна исправленная копия.</div>`}${copy && html`<div class="load" role="status"><${Bar} v=${copy.size ? copy.got / copy.size * 100 : 0} tone=${copy.state === 'fail' ? 'bad' : ''} label="Подготовка копии"/><span class=${'xs num ' + (copy.state === 'fail' ? 'err' : 'muted')}>${copy.state === 'fail' ? copy.why : `Готовлю копию: ${gb(copy.got)} из ${gb(copy.size)}`}</span></div>`}</div>
    <${Tps} f=${plan}/>
    <div class="row" onClick=${e => e.stopPropagation()}>${m.foreign ? copy && copy.state !== 'fail' ? html`<button class="btn s" onClick=${() => run('pause', { id: copy.id })}>Отменить</button>` : html`<button class="btn s on" onClick=${ready}>Подготовить</button>` : st === 'ready' ? html`<button class="btn s" onClick=${stop}>Выгрузить</button>` : busy ? html`<button class="btn s" disabled=${st === 'stopping'} onClick=${stop}><${Spin}/>${st === 'starting' ? 'Отменить' : 'Выгружаю'}</button>` : html`<button class="btn s on" onClick=${start}><${I} n="play"/>Запустить</button>`}</div>
  </div>${open && html`<div class="more">${m.light ? html`<p class="sm muted">Эта модель выполняет голосовые команды. Ей хватает контекста 8K, поэтому он не меняется.</p>` : html`<${Contexts} f=${plan} ctx=${ctx} onPick=${pick}/>`}
    <div class="row">${!m.light && !m.foreign && html`<button class="btn s" onClick=${() => run('set', { key: 'easy', value: 'local:' + m.path })}><${I} n="mic"/>Для голосовых команд</button><button class="btn s" onClick=${() => run('set', { key: 'hard', value: 'local:' + m.path }).then(r => r !== undefined && say('Трудные задачи будет решать ' + m.name))}><${I} n="bolt"/>Для трудных задач</button>`}<button class="btn s" onClick=${() => run('reveal', { path: m.path })}><${I} n="folder"/>Показать в папке</button></div></div>`}</div>`;
}

function ShopModel({ e, jobs, open, toggle, go }) {
  const best = e.builds.reduce((a, b) => { const ok = x => x.plan.now.place !== 'disk' && x.plan.now.write >= 8; return !a || (ok(b) && (!ok(a) || b.size > a.size)) ? b : a; }, null);
  const [q, setQ] = useState(best?.quant), b = e.builds.find(x => x.quant === q) ?? best;
  const [ctx, f, pick] = useCtx(b?.ctx ?? 8192, { repo: e.repo, quant: b?.quant });
  if (!b) return null;
  const plan = f ?? b.plan, job = jobs.find(j => j.repo === e.repo && j.quant === b.quant && j.state !== 'done');
  const get = async () => { if ((await run('download', { repo: e.repo, quant: b.quant })) !== undefined) say('Скачивание началось. Ход виден в «Загрузках».'); };
  return html`<div class="m"><div class="top" ...${fold(open, toggle)}><${I} n="models"/><div style="min-width:0"><div class="name">${e.title} <span class="xs muted">${e.maker} · ${e.released}</span></div><div class="xs muted">${e.about}</div><div style="margin-top:5px"><${Fit} p=${plan.now}/></div></div><${Tps} f=${plan}/>
    <div class="row" onClick=${x => x.stopPropagation()}>${b.have ? html`<span class="badge ok">Скачана</span>` : job ? html`<button class="btn s" onClick=${() => go('downloads')}>${job.state === 'run' ? Math.floor(job.got / job.size * 100) + '%' : 'В загрузках'}</button>` : html`<button class="btn s on" onClick=${get}><${I} n="download"/>${gb(b.size)}</button>`}</div></div>
  ${open && html`<div class="more"><div class="col"><span class="cap">Вариант</span><div class="row">${e.builds.map(x => html`<button key=${x.quant} class=${'btn s ' + (x.quant === b.quant ? 'tick' : '')} aria-pressed=${x.quant === b.quant} onClick=${() => setQ(x.quant)}>${x.quant} · ${gb(x.size)}</button>`)}</div><span class="xs muted">Больше бит — точнее ответы, но больше файл. Лицензия ${e.license}.</span></div><${Contexts} f=${plan} ctx=${ctx} onPick=${pick}/></div>`}</div>`;
}

function Search({ jobs, go }) {
  const [t, setT] = useState(''), [list, setList] = useState(null), [busy, setBusy] = useState(false), [repo, setRepo] = useState(null), [files, setFiles] = useState(null), [probe, setProbe] = useState({});
  const find = async e => { e.preventDefault(); if (!t.trim()) return; setBusy(true); setRepo(null); setList(await run('search', { text: t }) ?? null); setBusy(false); };
  const show = async r => { setRepo(r); setFiles(null); setProbe({}); const f = await run('repo', { repo: r }); if (f) setFiles(f.builds); else setRepo(null); };
  const look = async b => { setProbe(p => ({ ...p, [b.file]: 'busy' })); const r = await run('probe', { repo, file: b.file }); setProbe(p => ({ ...p, [b.file]: r })); };
  return html`<div class="card col"><h2>Найти другую модель</h2><p class="sm muted">Поиск по Hugging Face среди файлов GGUF. Эти модели «Кира» не проверяла.</p>
    <form class="row" onSubmit=${find}><input type="search" style="flex:1" placeholder="Например, gemma 4 или coder" value=${t} onInput=${e => setT(e.target.value)} aria-label="Название модели"/><button class="btn" disabled=${busy}>${busy ? html`<${Spin}/>` : html`<${I} n="search"/>`}${busy ? 'Ищу' : 'Найти'}</button></form>
    ${list && !repo && (list.length ? html`<table><thead><tr><th>Модель</th><th class="num">Параметров</th><th class="num">Контекст</th><th class="num">Скачиваний</th></tr></thead><tbody>${list.map(m => html`<tr key=${m.repo} class="go" tabindex="0" onClick=${() => show(m.repo)} onKeyDown=${e => e.key === 'Enter' && show(m.repo)}><td>${m.repo}</td><td class="num">${num(m.params / 1e9, 1)} млрд</td><td class="num">${m.ctx_max ? kctx(m.ctx_max) : '—'}</td><td class="num">${num(m.downloads)}</td></tr>`)}</tbody></table>` : html`<p class="muted">Ничего не нашлось.</p>`)}
    ${repo && html`<div class="col"><div class="row"><button class="btn s" onClick=${() => setRepo(null)}>Назад</button><b>${repo}</b></div>${files ? html`<table><thead><tr><th>Вариант</th><th class="num">Размер</th><th>Пойдёт ли здесь</th><th></th></tr></thead><tbody>${files.map(b => { const p = probe[b.file]; return html`<tr key=${b.file}><td>${b.quant}</td><td class="num">${gb(b.size)}</td><td>${p === 'busy' ? html`<span class="row"><${Spin}/>Смотрю</span>` : p ? html`<div class="row"><${Fit} p=${p.plan.now}/><span>≈ ${about(p.plan.now.write)} т/с при ${kctx(p.ctx)}</span></div>` : html`<button class="btn s" onClick=${() => look(b)}>Оценить</button>`}</td><td class="num"><button class="btn s on" disabled=${jobs.some(j => j.build === b.file)} onClick=${async () => { if (await run('fetch', { repo, file: b.file }) !== undefined) go('downloads'); }}>Скачать</button></td></tr>`; })}</tbody></table>` : html`<${Wait} t="Смотрю файлы" rows=${2}/>`}</div>`}</div>`;
}

function Strata() {
  const [s] = usePoll('strata', 2500);
  if (!s) return html`<${Wait} t="Спрашиваю Strata" rows=${2}/>`;
  if (!s.open) return html`<div class="card col"><h2>Strata закрыта</h2><p class="muted">Откройте её, и здесь появятся её модели. Для работы «Киры» это не обязательно.</p></div>`;
  return html`<div class="card col"><h2>Модели Strata</h2><p class="sm muted">Их запускает сама Strata своим движком.${s.job ? ` Сейчас: ${s.job[0]}${s.job[1] != null ? ', ' + s.job[1] + '%' : ''}.` : ''}</p>${(s.job || s.moving) && html`<${Bar} v=${s.job?.[1] ?? 0} tone=${s.job?.[1] != null ? '' : 'wait'} label="Работа Strata"/>`}
    ${s.models.length ? s.models.map(m => { const on = s.loaded.includes(m.id); return html`<div key=${m.id} class="row"><span class=${'dot ' + (on ? 'ok' : '')}></span><b style="flex:1">${m.name}</b>${on ? html`<button class="btn s" onClick=${() => run('strata_drop')}>Выгрузить</button>` : html`<button class="btn s on" disabled=${!m.ready || s.moving || !!s.job} onClick=${() => run('strata_load', { id: m.id })}>Загрузить</button>`}</div>`; }) : html`<p class="muted">В Strata ещё нет скачанных моделей.</p>`}</div>`;
}

const Free = ({ name, free, total }) => html`<div class="col" style="gap:6px"><div class="row" style="justify-content:space-between"><b>${name}</b><span class="num"><b>${gib(free)}</b> <span class="muted">из ${gib(total)} ГБ свободно</span></span></div><${Bar} v=${total ? free / total * 100 : 0} tone="" label=${name}/></div>`;

function Models({ s, go }) {
  const [m, set] = usePoll('models', 5000), [tab, setTab] = useState('have'), [open, setOpen] = useState(null);
  useEffect(() => { call('models').then(set).catch(() => {}); }, [s.found, s.slots.map(x => x.path + x.state).join(), s.cfg.light_file, s.cfg.context]);
  if (!m) return html`<div class="wrap"><${Wait} t="Определяю, что подойдёт этому компьютеру"/><${Wait} t="Читаю список моделей" rows=${4}/></div>`;
  const folder = async cmd => { const p = await pick('pick_folder'); if (p) await run(cmd, { path: p }); };
  const { hw, advice: a } = m;
  return html`<div class="wrap"><div class="card col"><div class="row"><h2>Что потянет этот компьютер</h2><span class="muted sm">${a.stars} из 5</span></div><p>${a.text}</p>
      <div class="picks">${a.picks.map(p => { const e = m.shop.find(x => x.repo === p.repo), b = e?.builds.find(x => x.quant === p.quant), job = s.jobs.find(j => j.repo === p.repo && j.quant === p.quant && j.state !== 'done'); return html`<div class="pick" key=${p.role}><div class="row muted sm"><${I} n=${ROLE[p.role][0]}/>${ROLE[p.role][1]}</div><b>${p.title}</b><div class="sm muted">${p.quant}, ${gb(b?.size ?? 0)}: ${p.why} при контексте ${kctx(p.plan.ctx)}.</div>${b?.have ? html`<span class="badge ok">Скачана</span>` : job ? html`<button class="btn s" onClick=${() => go('downloads')}>В загрузках</button>` : html`<button class="btn s on" onClick=${async () => { if (await run('download', { repo: p.repo, quant: p.quant }) !== undefined) go('downloads'); }}><${I} n="download"/>Скачать</button>`}</div>`; })}</div>
      <p class="xs muted">${m.exact ? 'Скорость уточнена по настоящим ответам на этом компьютере.' : hw.gpu_source === 'нет данных' ? 'Замеров такой видеокарты нет: точная скорость появится после первого ответа модели.' : `Скорость — оценка (${hw.gpu_source}, llama.cpp Vulkan). После первого ответа её заменит настоящий замер.`}</p></div>
    <div class="two"><div class="col"><div class="row"><${Seg} value=${tab} onChange=${t => { setTab(t); setOpen(null); }} options=${[['have', `На компьютере (${m.locals.length})`], ['shop', 'Скачать'], ...(s.strata || tab === 'strata' ? [['strata', 'Strata']] : []), ['cloud', 'Через интернет']]}/>${tab === 'have' && html`<button class="btn s" disabled=${s.scanning} onClick=${() => run('scan')}>${s.scanning ? html`<${Spin}/>` : html`<${I} n="refresh"/>`}${s.scanning ? 'Ищу' : 'Обновить'}</button>`}</div>
      ${tab === 'have' && (m.locals.length ? html`<div class="list">${m.locals.map(x => html`<${LocalModel} key=${x.path} m=${x} jobs=${s.jobs} slot=${s.slots.find(y => y.path === x.path)} open=${open === x.path} toggle=${() => setOpen(open === x.path ? null : x.path)}/>`)}</div>` : s.scanning ? html`<${Wait} t="Ищу модели на диске"/>` : html`<div class="card col"><h3>Моделей пока нет</h3><p class="muted">Скачайте модель или добавьте папку, где уже лежат файлы GGUF.</p></div>`)}
      ${tab === 'shop' && html`<div class="list">${m.shop.map(e => html`<${ShopModel} key=${e.repo} e=${e} jobs=${s.jobs} go=${go} open=${open === e.repo} toggle=${() => setOpen(open === e.repo ? null : e.repo)}/>`)}</div><${Search} jobs=${s.jobs} go=${go}/>`}
      ${tab === 'strata' && html`<${Strata}/>`}${tab === 'cloud' && html`<h3>По подписке</h3><div class="card" style="padding-block:6px"><${Subs} s=${s} go=${go}/></div><h3>По ключу</h3><div class="card" style="padding-block:6px"><${Providers} s=${s} go=${go}/></div>`}</div>
    <div class="col"><div class="card col"><h2>Этот компьютер</h2>${hw.vram > 0 ? html`<${Free} name="Видеопамять" free=${hw.vram_free} total=${hw.vram}/>` : html`<p class="muted">Видеокарта не видна.</p>`}<${Free} name="ОЗУ" free=${hw.ram_free} total=${hw.ram}/><p class="xs muted">${[hw.gpu, hw.cpu].filter(Boolean).join(' · ')}</p></div>
      <div class="card col"><h2>Папки с моделями</h2>${m.store ? html`<span class="sm muted">Сюда скачиваются новые:</span><div class="path">${m.store}</div>` : html`<p class="sm">${m.store_why}</p>`}<button class="btn s" onClick=${() => folder('store')}>${m.store ? 'Изменить' : 'Выбрать папку'}</button>
        ${m.folders.length > 0 && html`<span class="sm muted">Где искать готовые:</span>${m.folders.map(f => html`<div key=${f} class="row" style="flex-wrap:nowrap"><div class="path" style="flex:1">${f}</div>${s.cfg.folders.includes(f) && html`<button class="btn ic s" title="Не искать здесь" aria-label=${'Не искать в ' + f} onClick=${() => run('folder_drop', { path: f })}><${I} n="x"/></button>`}</div>`)}`}<button class="btn s" onClick=${() => folder('folder_add')}><${I} n="folder-plus"/>Добавить папку</button></div></div></div></div>`;
}

const JOB = { run: 'Скачивается', check: 'Проверяю файл', pause: 'Остановлено', done: 'Готово', fail: 'Ошибка' };
const Downloads = ({ s, go }) => html`<div class="wrap">${s.jobs.length ? s.jobs.slice().reverse().map(j => { const p = j.size ? j.got / j.size * 100 : 0; return html`<div class="card col" key=${j.id}><div class="row"><b style="flex:1">${j.title}${j.quant === 'copy' ? ' · исправленная копия' : j.title.includes(j.quant) ? '' : ' ' + j.quant}</b><span class=${'badge ' + (j.state === 'done' ? 'ok' : j.state === 'fail' ? 'bad' : '')}>${j.quant === 'copy' && j.state === 'run' ? 'Готовлю' : JOB[j.state]}</span></div>${j.state !== 'done' && html`<${Bar} v=${p} tone="" label="Скачано"/>`}
  <div class="row sm muted num"><span>${gb(j.got)} из ${gb(j.size)}</span>${j.speed > 0 && html`<span>${mbs(j.speed)}</span><span>осталось ${left((j.size - j.got) / j.speed)}</span>`}<span class="grow"></span>${j.state === 'run' && html`<button class="btn s" onClick=${() => run('pause', { id: j.id })}><${I} n="pause"/>Остановить</button>`}${['pause', 'fail'].includes(j.state) && html`${j.quant !== 'copy' && html`<button class="btn s on" onClick=${() => run('resume', { id: j.id })}><${I} n="play"/>Продолжить</button>`}<button class="btn s no" onClick=${() => run('drop', { id: j.id })}>Убрать</button>`}${j.state === 'done' && html`<button class="btn s on" onClick=${() => go('models')}>К моделям</button>`}</div>${j.why && html`<p class="sm err">${j.why}</p>`}</div>`; }) : html`<div class="card col"><h2>Загрузок нет</h2><p class="muted">Выберите модель в разделе «Модели».</p><button class="btn on" style="justify-self:start" onClick=${() => go('models')}>Открыть «Модели»</button></div>`}</div>`;

/** Показатели и их набор — как в мониторе Strata. Нет данных от драйвера — так и написано. */
const Metric = ({ label, v, unit, sub, data, max, data2, hint, more, wide }) => html`<section class=${'card metric' + (wide ? ' wide' : '')} aria-label=${label}><div class="l" title=${hint}>${label}</div><div class="pair"><div><div class="v num">${v}<small>${v === '—' ? '' : unit}</small></div><div class="xs muted">${sub}</div></div>${more}</div>${data && html`<${Spark} data=${data} data2=${data2} max=${max} label=${label}/>`}</section>`;
const top = (a, floor) => Math.max(floor, ...a.map(x => x ?? 0)) * 1.1;
const PHASE = { reading: ['Читает запрос', 'busy'], thinking: ['Думает', 'busy'], writing: ['Пишет ответ', 'busy'] };
const ENDED = { done: 'Готово', stopped: 'Остановлен', max: 'Упёрся в предел', error: 'Ошибка', reading: 'Читает', thinking: 'Думает', writing: 'Пишет' };
const live = r => r && r.state in PHASE;
const took = ms => ms < 1000 ? num(ms) + ' мс' : ms < 60000 ? num(ms / 1000, 1) + ' с' : left(ms / 1000);
const many = (n, a, b, c) => { if (EN) return n === 1 ? a : c; const d = n % 10, h = n % 100; return d === 1 && h !== 11 ? a : d > 1 && d < 5 && (h < 12 || h > 14) ? b : c; };
const tok = n => num(n) + ' ' + many(n, 'токен', 'токена', 'токенов');
const Fact = ({ t, children }) => html`<div><dt>${t}</dt><dd class="num">${children}</dd></div>`;
function MonitorPage({ s }) {
  const [m] = usePoll('monitor', 1000), [view, setView] = useState(localStorage.monitor === 'more' ? 'more' : 'main'), [all, setAll] = useState(false);
  const slot = s.slots.filter(x => x.state === 'ready').sort((a, b) => a.light - b.light)[0], loading = s.slots.find(x => x.state === 'starting');
  if (!m) return html`<div class="wrap"><${Wait} t="Снимаю показания"/></div>`;
  const { now: n, past, requests: rq, totals: t } = m, g = n.gpus[0], of = k => past.map(p => p[k]), more = view === 'more';
  const run = rq.find(live), last = rq.find(r => r.state === 'done' || r.state === 'max' || r.state === 'stopped'), cur = run ?? last;
  const ctx = slot?.ctx, used = cur && cur.prompt != null ? cur.prompt + (cur.written ?? 0) : slot?.speed ? slot.speed.prompt + slot.speed.written : null, fill = used != null && ctx ? used / ctx * 100 : null;
  const part = run?.state === 'reading' ? (run.prompt ? (run.read ?? 0) / run.prompt * 100 : null) : run?.written != null && run.limit ? run.written / run.limit * 100 : null;
  const detail = run?.state === 'reading' && run.prompt ? `${num(run.read)} из ${tok(run.prompt)}` : run?.written != null ? `${tok(run.written)} · ${num(run.write_tps, 1)} токенов/с` : !run && last?.written != null ? `Последний ответ: ${tok(last.written)}${last.write_tps ? `, ${num(last.write_tps, 1)} токенов/с` : ''}` : '';
  const when = run ? 'сейчас' : last ? 'последний ответ' : 'ответов ещё не было', no = 'драйвер не сообщает';
  const rd = n.disks.reduce((a, d) => d.read != null ? (a ?? 0) + d.read : a, null), wr = n.disks.reduce((a, d) => d.write != null ? (a ?? 0) + d.write : a, null);
  const rate = b => b == null ? ['—', ''] : b >= 2 ** 30 ? [num(b / 2 ** 30, 1), 'ГБ/с'] : [num(b / 2 ** 20, 1), 'МБ/с'];
  const facts = [n.energy != null && ['Энергия с запуска', n.energy >= 1000 ? num(n.energy / 1000, 2) + ' кВт·ч' : num(n.energy, 1) + ' Вт·ч'], g?.fan != null && ['Вентилятор', num(g.fan) + '%' + (g.fan_rpm ? ` · ${num(g.fan_rpm)} об/мин` : '')], g?.fan == null && g?.fan_rpm != null && ['Вентилятор', num(g.fan_rpm) + ' об/мин'], g?.clock != null && ['Частота карты', num(g.clock) + ' МГц'], g?.mem_clock != null && ['Частота видеопамяти', num(g.mem_clock) + ' МГц'], g?.hot != null && ['Самая горячая точка', num(g.hot) + ' °C']].filter(Boolean);
  const lines = all ? rq : rq.slice(0, 12), models = new Set(rq.map(r => r.model)).size > 1;
  return html`<div class="wrap"><div class="row"><${Seg} value=${view} onChange=${v => { localStorage.monitor = v; setView(v); }} options=${[['main', 'Обзор'], ['more', 'Подробно']]}/><span class="sm muted">«Видеокарта» — насколько она занята работой, «Видеопамять» — сколько в ней занято места.</span></div>
  <section class="card col" aria-label="Состояние модели"><div class="row"><h2>${slot?.name ?? loading?.name ?? s.cli?.name ?? 'Модель не запущена'}</h2><span class="grow"></span><span class=${'badge ' + (run ? '' : slot ? 'ok' : '')}>${run ? PHASE[run.state][0] : loading ? 'Загружается' : slot || s.cli ? 'Ждёт запроса' : 'Нет модели'}</span></div>
    <div class="row sm muted num"><span>${slot ? `Работает ${clock(slot.since)} · контекст ${kctx(slot.ctx)}${slot.layers ? ` · слоёв на карте ${slot.layers[0]} из ${slot.layers[1]}` : ''}` : ''}</span><span class="grow"></span><span>${detail}</span></div><${Bar} v=${part ?? 0} tone=${run && part == null ? 'wait' : ''} label="Ход ответа"/></section>
  <div class=${'metrics' + (more ? ' more' : '')}>
    <${Metric} label="Скорость ответа" v=${num(cur?.write_tps, 1)} unit="токенов/с" sub=${when} wide data=${of('tps')} data2=${of('prompt_tps')} max=${top(of('tps'), 10)} more=${html`<div><div class="v num">${num(cur?.read_tps)}<small>${cur?.read_tps ? 'токенов/с' : ''}</small></div><div class="xs muted">чтение запроса</div></div>`}/>
    <${Metric} label="Загрузка видеокарты" hint="Доля времени, когда видеокарта была занята работой" v=${num(g?.load)} unit="%" sub=${g?.name ?? 'не видна'} data=${of('gpu')}/>
    <${Metric} label="Видеопамять" v=${g?.used != null ? gib(g.used) : '—'} unit=${g ? '/ ' + gib(g.vram) + ' ГБ' : ''} sub="занято всеми программами" data=${of('vram')}/>
    ${more && html`<${Metric} label="Температура карты" v=${num(g?.temp)} unit="°C" sub=${g?.temp != null ? g.name : no} data=${of('temp')} max=${90}/>
    <${Metric} label="Мощность карты" v=${num(g?.power)} unit="Вт" sub=${g?.power == null ? no : g.power_max ? `предел ${num(g.power_max)} Вт` : 'потребляет видеокарта'} data=${of('power')} max=${g?.power_max ?? top(of('power'), 50)}/>
    <${Metric} label="PCIe" v=${g?.pcie ? 'Gen' + g.pcie[0] : '—'} unit=${g?.pcie ? 'x' + g.pcie[1] : ''} sub=${g?.pcie ? 'в покое карта снижает скорость сама' : no}/>`}
    <${Metric} label="Процессор" v=${num(n.cpu)} unit="%" sub=${`${n.cpu_name} · ядер ${n.cores}, потоков ${n.threads}`} wide=${more} data=${of('cpu')}/>
    ${more && html`<${Metric} label="Чтение с диска" v=${rate(rd)[0]} unit=${rate(rd)[1]} sub=${wr == null ? '' : `запись ${rate(wr).join(' ')}`} wide data=${of('read')} max=${top(of('read'), 5e7)}/>`}
    <${Metric} label="ОЗУ" v=${gib(n.ram_used)} unit=${'/ ' + gib(n.ram) + ' ГБ'} sub=${num(n.ram_used / n.ram * 100) + '% занято'} data=${of('ram')}/>
  </div>
  ${more && facts.length > 0 && html`<section class="card"><dl class="facts">${facts.map(([k, v]) => html`<${Fact} key=${k} t=${k}>${v}<//>`)}</dl></section>`}
  <div class="fill"><section class="card col" style="justify-items:center;align-content:start"><h2 style="justify-self:start">Контекст</h2><${Gauge} v=${fill ?? 0} top=${fill == null ? '—' : num(fill) + '%'} sub=${used == null ? 'нет ответов' : `${num(used)} / ${kctx(ctx ?? 0)}`}/><span class="xs muted">заполнен последним разговором</span></section>
  <section class="card col" style="align-content:start"><h2>Диски</h2><table><thead><tr><th>Диск</th><th style="width:24%">Место</th><th class="num">Свободно</th><th class="num">Занятость</th><th class="num">Чтение</th><th class="num">Запись</th></tr></thead><tbody>${n.disks.map(d => html`<tr key=${d.name}><td><b>${d.name}</b></td><td><${Bar} v=${(d.total - d.free) / d.total * 100} label=${'Занято на ' + d.name}/></td><td class="num">${gb(d.free)} из ${gb(d.total)}</td><td class="num">${d.busy != null ? num(d.busy) + '%' : '—'}</td><td class="num">${d.read != null ? mbs(d.read) : '—'}</td><td class="num">${d.write != null ? mbs(d.write) : '—'}</td></tr>`)}</tbody></table></section></div>
  ${more && html`<section class="card col"><div class="row"><h2 style="flex:1">Последние запросы</h2>${rq.length > 12 && html`<button class="btn s" onClick=${() => setAll(!all)}>${all ? 'Свернуть' : `Показать все (${rq.length})`}</button>`}</div>
    ${rq.length ? html`<div style="overflow-x:auto"><table><thead><tr><th>Время</th><th>Состояние</th>${models && html`<th>Модель</th>`}<th class="num">Запрос</th><th class="num">Повторно</th><th class="num">Ответ</th><th class="num">Токенов/с</th><th class="num">Первое слово</th><th class="num">Всего</th></tr></thead><tbody>${lines.map(r => html`<tr key=${r.id}><td class="num">${at(r.at)}</td><td>${ENDED[r.state]}</td>${models && html`<td>${r.model}</td>`}<td class="num">${num(r.prompt)}</td><td class="num">${num(r.reused)}</td><td class="num">${num(r.written)}</td><td class="num">${num(r.write_tps, 1)}</td><td class="num">${r.first_s != null ? took(r.first_s * 1000) : '—'}</td><td class="num">${took(r.ms)}</td></tr>`)}</tbody></table></div>` : html`<p class="muted">Запросов ещё не было.</p>`}</section>
  <section class="card"><h2 style="padding-bottom:12px">С запуска программы</h2><dl class="facts"><${Fact} t="Запросов">${num(t.requests)}<//><${Fact} t="Токенов в запросах">${num(t.prompt)}<//><${Fact} t="Токенов в ответах">${num(t.written)}<//><${Fact} t="Средняя скорость ответа">${t.write_tps ? num(t.write_tps, 1) + ' токенов/с' : '—'}<//><${Fact} t="Средняя скорость чтения">${t.read_tps ? num(t.read_tps) + ' токенов/с' : '—'}<//><${Fact} t="Первое слово в среднем">${t.first_s != null ? took(t.first_s * 1000) : '—'}<//><${Fact} t="Взято повторно">${t.reused ? tok(t.reused) : '—'}<//><${Fact} t="Запросов с повторным">${num(t.reusing)} из ${num(t.requests)}<//></dl></section>`}</div>`;
}

function Compose({ send, hint, busy, stop, extra, before }) {
  const [t, setT] = useState(''), box = useRef();
  const go = () => { if (t.trim() && !busy) { send(t.trim()); setT(''); } };
  useEffect(() => { box.current.style.height = 'auto'; box.current.style.height = Math.min(150, box.current.scrollHeight) + 'px'; }, [t]);
  return html`<div class="compose"><div>${before}<textarea ref=${box} rows="1" placeholder=${hint} aria-label=${hint} value=${t} onInput=${e => setT(e.target.value)} onKeyDown=${e => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); go(); } }}></textarea>${extra}${busy ? html`<button class="btn ic no" title="Остановить" aria-label="Остановить" onClick=${stop}><${I} n="stop"/></button>` : html`<button class="btn ic on" title="Отправить" aria-label="Отправить" disabled=${!t.trim()} onClick=${go}><${I} n="arrow-up"/></button>`}</div></div>`;
}
const useBottom = dep => { const r = useRef(), stick = useRef(true); useEffect(() => { if (r.current && stick.current) r.current.scrollTop = r.current.scrollHeight; }, [dep]); return { ref: r, onScroll: e => { const x = e.currentTarget; stick.current = x.scrollHeight - x.scrollTop - x.clientHeight < 60; } }; };

/** Кружок: большой в пустом разговоре, маленький в строке ввода. Щелчок включает и выключает микрофон. */
function Orb({ s, mini }) {
  const c = useRef(), t = s.muted ? 'Включить микрофон' : 'Выключить микрофон';
  useEffect(() => { const o = liveOrb(c.current), f = () => o.run(!document.hidden); f(); document.addEventListener('visibilitychange', f); return () => { document.removeEventListener('visibilitychange', f); o.close(); }; }, []);
  return html`<button class=${'orb' + (mini ? ' mini' : '')} title=${t} aria-label=${t} onClick=${() => run('mute', { on: !s.muted })}><canvas ref=${c}></canvas></button>`;
}
function Kira({ s, go }) {
  const a = useAccess(s.mic?.level > 0), need = a && (!a.windows || !a.microphone);
  const { status, ask, detail, offer, lines } = s.shown, b = useBottom(lines.length);
  const act = async () => { const r = await run('offer'); if (r === 'restart') shell('restart'); else if (r === 'key') go('settings'); else if (r) go(r); };
  return html`<div class="talk" ...${b}>${lines.length ? html`<div class="grow"></div>${lines.map((l, i) => html`<div key=${i} class=${'line ' + l.who}><div class="b" data-raw>${l.text}</div>${l.files && html`<div class="from">${l.files.map(f => html`<span key=${f}><button class="btn s" title=${f} onClick=${() => run('file_open', { path: f })}><${I} n="file"/>${f.split(/[\\/]/).pop()}</button><button class="btn ic s" title="Показать в папке" aria-label=${'Показать в папке ' + f} onClick=${() => run('file_show', { path: f })}><${I} n="folder"/></button></span>`)}</div>`}${s.missable && !s.busy && l.who === 'kira' && i === lines.length - 1 && html`<div class="from"><button class="btn s quiet" title="Запомнить на этом компьютере просьбу и то, что сделано" onClick=${() => run('miss')}>Сделала не то</button></div>`}</div>`)}` : need ? html`<div class="hello"><h2>Кире нужны разрешения</h2><p class="muted">Нажмите «Разрешить» и включите Киру в открывшемся окне. Это нужно один раз.</p><div class="card group" style="width:min(560px,100%);text-align:left;padding:2px 20px"><${AccessRows} a=${a}/></div></div>` : html`<div class="hello"><${Orb} s=${s}/><h2 role="status">${s.muted ? 'Микрофон выключен' : status || 'Запускаюсь'}</h2><p class="muted">«${s.name}, открой калькулятор» или «${s.name}, какая погода?»</p></div>`}</div>
    <div class="over">${s.notices.map(n => html`<div key=${n.id} class="askbox" role="alert"><${I} n="clock"/><b style="flex:1">${n.text}</b><button class="btn" onClick=${() => run('notice', { id: n.id, snooze: 600 })}>Ещё 10 минут</button><button class="btn on" onClick=${() => run('notice', { id: n.id })}>Хорошо</button></div>`)}
      ${s.dictating && html`<div class="askbox" role="status"><${I} n="pencil"/><span style="flex:1">Диктовка: печатаю сказанное туда, где стоит курсор.</span><button class="btn" onClick=${() => run('dictation', { on: false })}>Закончить</button></div>`}
      ${ask ? html`<div class="askbox" role="alertdialog"><div style="flex:1;min-width:0"><b>${asking(ask)}</b>${detail && html`<code data-raw>${detail}</code>`}</div><button class="btn" onClick=${() => run('reply', { yes: false })}>Нет</button><button class="btn on" onClick=${() => run('reply', { yes: true })}>Да</button></div>` : offer ? html`<div class="askbox"><span style="flex:1">${s.told}</span><button class="btn on" onClick=${act}>${offer.text}</button></div>` : s.resting ? html`<div class="askbox"><span style="flex:1">Игровой режим: модель выгружена, быстрые команды работают.</span><button class="btn" onClick=${() => run('game', { on: false })}>Вернуть модель</button></div>` : !s.cfg.toured ? html`<div class="askbox"><span style="flex:1">Кира умеет больше: напоминания, диктовка, работа с текстом, ваши файлы. Включите то, что пригодится.</span><button class="btn ic" title="Не сейчас" aria-label="Не сейчас" onClick=${() => run('set', { key: 'toured', value: true })}><${I} n="x"/></button><button class="btn on" onClick=${() => go('extras')}>Посмотреть</button></div>` : null}</div>
    <${Compose} hint="Напишите, если не хотите говорить" busy=${s.busy} stop=${() => run('halt')} send=${t => run('command', { text: t })} before=${lines.length > 0 && html`<${Orb} s=${s} mini/>`}/>`;
}

function Chat({ s, go }) {
  const c = s.chat, b = useBottom(c.log.length + (c.log.at(-1)?.text.length ?? 0)), [think, setThink] = useState(false), up = !!s.cli || s.slots.some(x => x.state === 'ready');
  return html`<div class="talk" ...${b}>${c.log.length ? c.log.map((l, i) => html`<div key=${i} class=${'line ' + (l.who === 'user' ? 'me' : 'kira')}>${l.text ? html`<div class="b" data-raw>${l.text}</div>` : html`<div class="b">Думаю</div>`}</div>`) : html`<div class="hello"><h2>Чат с моделью</h2><p class="muted">Здесь модель только отвечает и ничего не делает на компьютере.</p>${!up && html`<button class="btn on" onClick=${() => go('models')}>Запустить модель</button>`}</div>`}${c.why && html`<p class="sm err">${c.why}</p>`}</div>
    <${Compose} hint="Напишите сообщение" busy=${c.busy} stop=${() => run('chat_stop')} send=${t => run('chat', { text: t, think })} extra=${html`<button class=${'btn ' + (think ? 'tick' : '')} aria-pressed=${think} title="Дольше, зато точнее" onClick=${() => setThink(!think)}><${I} n="thinking"/>Думать</button>`}/>`;
}

const Row = ({ t, d, tall, children }) => html`<div class=${'set' + (tall ? ' tall' : '')}><div><h3>${t}</h3>${d && html`<p class="sm muted">${d}</p>`}</div><div>${children}</div></div>`;
const Group = ({ t, note, children }) => html`<section class="group"><h2>${t}</h2><div class="card">${children}</div>${note && html`<p class="xs muted">${note}</p>`}</section>`;
/** Как показывать кружок: рисунок экрана понятнее слов. */
const ORB = [['top', 'Поверх всех окон', 'Всегда на виду'], ['auto', 'Прятать при щелчке мимо', 'Вернётся, когда позовёте'], ['tray', MAC ? 'Только значок в строке меню' : 'Только значок у часов', 'Кружка на экране нет']];
const Tiles = ({ value, onChange }) => html`<div class="tiles" role="radiogroup" aria-label="Кружок на экране">${ORB.map(([id, t, d]) => html`<button key=${id} class="tile" role="radio" aria-checked=${value === id} onClick=${() => onChange(id)}><svg viewBox="0 0 160 92" aria-hidden="true"><defs><linearGradient id="og" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#2a6bff"/><stop offset=".55" stop-color="#ed3bb8"/><stop offset="1" stop-color="#26d3eb"/></linearGradient></defs><rect x="22" y="13" width="88" height="54" rx="6" fill="var(--surface)" stroke="var(--line)"/><path d="M31 24h36M31 33h58M31 42h48" stroke="var(--fill2)" stroke-width="4" stroke-linecap="round"/><rect y="81" width="160" height="11" fill="var(--fill)"/>${id === 'tray' ? html`<circle cx="136" cy="86.5" r="3.4" fill="url(#og)"/>` : html`<circle cx="112" cy="56" r="14" fill="url(#og)" opacity=${id === 'auto' ? .35 : 1}/>`}${id === 'auto' && html`<circle cx="112" cy="56" r="14" fill="none" stroke="var(--muted)" stroke-dasharray="3 3"/><path d="M60 46l0 15 4-3.5 3 6 3-1.5-3-6 5.5-.5z" fill="var(--ink)" stroke="var(--surface)"/>`}</svg><b>${t}</b><span>${d}</span></button>`)}</div>`;
/** Светлое, тёмное или как в Windows: маленькое окно в каждом виде. */
const THEMES = [['light', 'Светлое'], ['dark', 'Тёмное'], ['auto', WIN ? 'Как в Windows' : 'Как в системе']];
const look = { light: ['#f5f5f7', '#e2e2e7', '#ffffff', '#c7c7cc'], dark: ['#161617', '#2a2a2d', '#38383c', '#636366'] };
const Mini = ({ c: [bg, side, card, text] }) => html`<g><rect width="160" height="92" fill=${bg}/><rect width="44" height="92" fill=${side}/><rect x="8" y="14" width="28" height="6" rx="3" fill="#0071e3"/><path d="M11 32h22M11 43h22M11 54h16" stroke=${text} stroke-width="4" stroke-linecap="round"/><rect x="56" y="14" width="92" height="28" rx="6" fill=${card}/><rect x="56" y="50" width="92" height="28" rx="6" fill=${card}/><path d="M65 28h42M65 64h58" stroke=${text} stroke-width="4" stroke-linecap="round"/></g>`;
const Themes = ({ value, onChange }) => html`<div class="tiles" role="radiogroup" aria-label="Оформление">${THEMES.map(([id, t]) => html`<button key=${id} class="tile" role="radio" aria-checked=${value === id} onClick=${() => onChange(id)}><svg viewBox="0 0 160 92" aria-hidden="true">${id === 'auto' ? html`<defs><clipPath id="half"><path d="M88 0h72v92H72z"/></clipPath></defs><${Mini} c=${look.light}/><g clip-path="url(#half)"><${Mini} c=${look.dark}/></g>` : html`<${Mini} c=${look[id]}/>`}</svg><b>${t}</b></button>`)}</div>`;
const Pick = ({ value, list, onChange, label }) => html`<select value=${value} aria-label=${label} onChange=${async e => { const x = e.currentTarget; if (await onChange(x.value) === false) x.value = value; }}>${!list.some(x => x.id === value) && html`<option value=${value}>Не выбрано</option>`}${list.map(x => html`<option key=${x.id} value=${x.id}>${x.name}</option>`)}</select>`;
const CLOUD = { claude: 'Claude', chatgpt: 'ChatGPT', openai: 'OpenAI', gemini: 'Google Gemini', openrouter: 'OpenRouter', deepseek: 'DeepSeek', xai: 'xAI Grok', mistral: 'Mistral', groq: 'Groq', zai: 'Z.ai GLM', own: 'свой сервер' };
/** Перед тем как просьбы начнут уходить поставщику, спрашиваем — откуда бы его ни выбрали. */
const online = async (s, key, value, name) => !/^(api:|cli:|claude-)/.test(value) || (key === 'easy' ? [s.cfg.api && 'api:' + s.cfg.api, s.cfg.cli && 'cli:' + s.cfg.cli] : [s.cfg.hard]).includes(value) || sure(`${key === 'easy' ? 'Голосовые команды' : 'Трудные задачи'} будет выполнять ${name}`, `Туда через интернет будут уходить ваши просьбы, текст открытых окон${s.cfg.extra.includes('memory') ? ' и память о вас' : ''}. Выключить можно в любой момент.`, 'Включить');
/** Поставщики моделей: подключить по ключу, выбрать модель, отключить. */
function Providers({ s, go }) {
  const [p, , put] = useOnce('providers', [s.lists]), [id, setId] = useState(''), [key, setKey] = useState(''), [url, setUrl] = useState(''), [label, setLabel] = useState(''), [busy, setBusy] = useState(false);
  if (!p) return html`<${Wait} t="Смотрю, что подключено" rows=${1}/>`;
  const has = x => p.on.some(o => (o.group ?? o.id) === x), free = p.all.filter(x => x.id !== 'claude' || !has('claude')), more = !!id && has(id), now = p.all.find(x => x.id === id), own = id === 'own', does = async (cmd, args) => { const r = await run(cmd, args); if (r) put(r); return r; };
  const add = async e => { e.preventDefault(); setBusy(true); const r = await run('provider_add', { id, url, key, more, label: label.trim() }); setBusy(false); if (r) { setId(''); setKey(''); setUrl(''); setLabel(''); put(r); say(`${now.name}: подключено. Теперь выберите, что он будет делать: команды или трудные задачи.`); } };
  const role = o => [s.cfg.api === o.id && 'голосовые команды', (s.cfg.hard === 'api:' + o.id || (o.id === 'claude' && s.cfg.hard.startsWith('claude-'))) && 'трудные задачи'].filter(Boolean).join(', ');
  // Кто что делает. Переключатель сдвигаем сразу, не дожидаясь ядра: иначе быстрый второй щелчок понялся бы наоборот.
  const [hope, setHope] = useState({}), real = { easy: s.cfg.api, hard: s.cfg.hard.startsWith('api:') ? s.cfg.hard.slice(4) : '' }, who = { ...real, ...hope };
  useEffect(() => setHope({}), [s.cfg.api, s.cfg.hard]);
  const task = async (o, key, on) => {
    if (on && !await online(s, key, 'api:' + o.id, o.name)) return;
    setHope(h => ({ ...h, [key]: on ? o.id : '' }));
    const r = await run(on ? 'set' : 'task_off', on ? { key, value: 'api:' + o.id } : { what: key });
    if (r === undefined) setHope({}); else if (r) say(r);
  };
  const drop = async o => { const busy = role(o); if (await sure(`Удалить запись «${o.name}»?`, `Ключ${o.models.length ? ' и выбранная модель' : ''} сотрутся с этого компьютера. Чтобы подключить снова, ключ придётся вставить ещё раз.${busy ? `\n\nСейчас выполняет: ${busy}. Эту работу возьмёт модель на компьютере.` : ''}${o.id !== 'claude' ? '\n\nЕсли нужно только перестать пользоваться, удалять не обязательно: выключите переключатели, и ключ останется.' : ''}`, 'Удалить', true)) does('provider_drop', { id: o.id }); };
  return html`${p.on.length > 0 && html`<p class="sm muted" style="padding:14px 0 2px">Переключатели решают, что делает модель. Включите у другой — задача перейдёт к ней. Выключите — её возьмёт модель на этом компьютере, а ключ останется.</p>`}${p.on.map(o => html`<div key=${o.id} class="set tall"><div><h3>${o.name}</h3><p class="sm muted">${o.url || o.note || (role(o) ? 'Выполняет: ' + role(o) : 'Подключён, пока не используется')}</p></div><div class="row">
      ${o.models.length > 0 && html`<${Model} o=${o} pick=${m => does('provider_model', { id: o.id, model: m })}/>`}
      <span class="grow"></span><button class="btn s no" onClick=${() => drop(o)}><${I} n="trash"/>Удалить</button></div>
      ${o.id !== 'claude' && html`<div class="tasks">${[['easy', 'Голосовые команды', who.easy === o.id], ['hard', 'Трудные задачи', who.hard === o.id]].map(([key, t, on]) => html`<label key=${key}><${Sw} on=${on} label=${`${o.name}: ${t.toLowerCase()}`} onChange=${v => task(o, key, v)}/><span>${t}</span></label>`)}</div>`}</div>`)}
    <form class="link-add" onSubmit=${add}><select key=${p.on.length} value=${id} aria-label="Поставщик моделей" onChange=${e => { setId(e.target.value); setKey(''); }}><option value="">Подключить поставщика…</option>${free.map(x => html`<option key=${x.id} value=${x.id}>${has(x.id) ? `${x.name}: ещё один аккаунт` : x.name}</option>`)}</select>
      ${now && html`${id !== 'claude' && (more || label) && html`<input type="text" maxlength="40" value=${label} placeholder="Название, например Работа" aria-label="Название аккаунта" onInput=${e => setLabel(e.target.value)}/>`}${own && html`<input type="text" value=${url} placeholder="https://сервер/v1" aria-label="Адрес сервера" onInput=${e => setUrl(e.target.value)}/>`}<input type="password" autocomplete="off" value=${key} placeholder=${own ? 'Ключ, если нужен' : 'Ключ API'} aria-label="Ключ API" onInput=${e => setKey(e.target.value)}/><button class="btn on" disabled=${busy || (more && !label.trim()) || (own ? !url.trim() : !key.trim())}>${busy ? html`<${Spin}/>Проверяю` : 'Подключить'}</button>
      <p class="xs muted">${own ? 'Подойдёт любой сервер, который понимает запросы OpenAI: LM Studio, Ollama, vLLM и другие.' : html`Ключ выдаёт сам поставщик: <span class="sel">${now.site}</span>.`} <button type="button" class="textlink" onClick=${() => { helpFor(id); go('help'); }}>Как подключить, по шагам</button></p>${busy && id === 'zai' && html`<p class="xs muted" role="status">Проверяю, какая из бесплатных моделей отвечает. Это займёт до минуты.</p>`}`}</form>`;
}
/** Моделей бывает несколько сотен: короткий список — выбором, длинный — с поиском по буквам. */
function Model({ o, pick }) {
  const [t, setT] = useState(o.model), nice = m => m.replace(/^models\//, ''); useEffect(() => setT(o.model), [o.model]);
  if (o.models.length <= 40) return html`<select value=${o.model} aria-label=${'Модель ' + o.name} onChange=${e => pick(e.target.value)}>${o.models.map(m => html`<option key=${m} value=${m}>${nice(m)}</option>`)}</select>`;
  return html`<input type="text" list=${'m-' + o.id} value=${t} aria-label=${'Модель ' + o.name} onInput=${e => { setT(e.target.value); if (o.models.includes(e.target.value) && e.target.value !== o.model) pick(e.target.value); }} onBlur=${() => setT(o.model)}/><datalist id=${'m-' + o.id}>${o.models.map(m => html`<option key=${m} value=${m}/>`)}</datalist>`;
}
/** ChatGPT: сколько думать над ответом и отвечать ли быстрее. У обычных просьб и у трудных задач — своё. Что умеет модель, говорит она сама. */
const EFFORT = { none: 'Без размышления', minimal: 'Самое малое', low: 'Малое', medium: 'Среднее', high: 'Высокое', xhigh: 'Очень высокое', max: 'Наибольшее', ultra: 'Предельное', persistent: 'Для долгих дел' };
function Power({ k, c, hard, set }) {
  const own = hard ? k.hard.startsWith('cli:') ? k.hard.slice(4) : k.hard === 'think' ? k.cli : '' : k.cli, m = own.startsWith('codex/') && c.gpt.find(x => x.id === own.slice(6));
  if (!m || !m.efforts.length) return null;
  const [e, f] = hard ? ['hard_effort', 'hard_fast'] : ['cli_effort', 'cli_fast'], now = [k[e], 'medium', m.efforts[0]].find(x => m.efforts.includes(x)), of = hard ? 'трудные задачи' : 'голосовые команды';
  return html`<${Row} t=${'Усилие: ' + of} d=${'Чем больше, тем умнее ответ, но дольше ждать и быстрее уходит лимит. После двух неудач Кира сама берёт высокое.' + (hard ? ' Эти же настройки — для поиска и долгих дел, если модель та же.' : '') + (m.fast ? ' С Fast ответ приходит раньше, а лимит уходит примерно вдвое быстрее.' : '')}><div class="row power"><${Pick} label=${'Усилие: ' + of} value=${now} list=${m.efforts.map(x => ({ id: x, name: EFFORT[x] ?? x }))} onChange=${v => set(e, v)}/>${m.fast && html`<label><${Sw} on=${k[f] ?? hard} label=${'Fast: ' + of} onChange=${v => set(f, v)}/><span>Fast</span></label>`}</div><//>`;
}
/** Модели по подписке: вход на странице самого ChatGPT или Claude, ключ не нужен. */
const PLAN = { free: 'Free', pro: 'Pro', max: 'Max', ultra: 'Ultra', team: 'Team', enterprise: 'Enterprise' };
function Subs({ s, go }) {
  const [x, , put] = useOnce('subs', [s.lists]), [busy, setBusy] = useState(''), [tok, setTok] = useState(null);
  if (!x) return html`<${Wait} t="Смотрю, какие подписки подключены" rows=${1}/>`;
  const does = async (cmd, who) => { setBusy(cmd + who); const r = await run(cmd, { who }); setBusy(''); if (r) put(r); };
  const kind = m => m.startsWith('codex/') ? 'chatgpt' : 'claude', uses = who => [s.cfg.cli && kind(s.cfg.cli) === who && 'голосовые команды', s.cfg.hard.startsWith('cli:') && kind(s.cfg.hard.slice(4)) === who && 'трудные задачи'].filter(Boolean).join(', ');
  const ready = who => uses(who) ? `Выполняет: ${uses(who)}.` : 'Готово. Нажмите «Использовать».';
  const start = async (model, name) => { const v = 'cli:' + model; if (await online(s, 'easy', v, name)) run('set', { key: 'easy', value: v }); };
  const paste = async e => { e.preventDefault(); const r = await run('sub_token', { token: tok }); if (r) { put(r); setTok(null); } };
  const forget = async () => { if (await sure('Отключить токен Claude?', 'Кира сотрёт его с этого компьютера. Сам токен от этого не перестанет действовать.', 'Отключить', true)) does('sub_out', 'claude'); };
  const out = async () => { if (await sure('Выйти из ChatGPT?', `Кира забудет ваш вход. Чтобы подключить снова, войдите ещё раз.${uses('chatgpt') ? `\n\nСейчас выполняет: ${uses('chatgpt')}. До нового входа Кира будет только просить войти.` : ''}`, 'Выйти', true)) does('sub_out', 'chatgpt'); };
  /** Одинаковое у обеих: войти, подождать, пользоваться. */
  const row = (who, name, state, d, best, more) => { const a = x[who]; return html`<div class="set sub"><div><h3>${name}</h3><p class="sm muted">${d}</p>${a.load != null && html`<${Bar} v=${a.load} tone="" label="Загрузка Claude Code"/>`}</div>
      <div class="row">${a.waiting || a.trying || a.load != null ? html`<${Spin}/>${a.page && html`<button class="btn s" onClick=${() => does('sub_page', who)}>Открыть страницу ещё раз</button>`}<button class="btn s" onClick=${() => does('sub_stop', who)}>Отменить</button>`
      : state === 'in' ? html`${!uses(who) && best && html`<button class="btn s on" onClick=${best}>Использовать</button>`}${more}<span class=${'badge ' + (a.limit || a.full ? 'warn' : 'ok')}>${a.limit || a.full ? 'Лимит' : 'Подключено'}</span>`
      : state === '' ? a.why ? html`<button class="btn s" disabled=${!!busy} onClick=${() => does('sub_look', who)}>${busy ? html`<${Spin}/>` : html`<${I} n="refresh"/>`}Проверить снова</button>` : html`<${Spin}/>`
      : html`${a.token ? more : html`<button class="btn s" onClick=${() => { helpFor(who === 'claude' ? 'claude-plan' : who); go('help'); }}>Как подключить</button>`}<button class="btn s on" disabled=${!!busy} onClick=${() => does('sub_login', who)}>${busy === 'sub_login' + who && html`<${Spin}/>`}Войти</button>`}</div></div>`; };
  const g = x.chatgpt, c = x.claude, page = 'Войдите на странице, которая открылась в браузере. Кира сама заметит вход.';
  return html`${row('chatgpt', 'ChatGPT', g.state, g.waiting ? page : g.state === 'in' ? `${g.who ? `Вход выполнен: ${g.who}. ` : 'Вход выполнен. '}${g.full ? 'Лимит исчерпан: его можно посмотреть и изменить на сайте ChatGPT.' : ready('chatgpt')}` : g.state === '' ? g.why || 'Проверяю' : g.why || 'Для подписки Plus или Pro. Откроется страница ChatGPT, устанавливать ничего не нужно.',
      g.best && (() => start('codex/' + g.best, `${g.models.find(m => m.id === g.best)?.name ?? g.best} по подписке ChatGPT`)), html`<button class="btn s" onClick=${() => run('site', { id: 'usage' })}>Расход</button><button class="btn s" onClick=${out}>Выйти</button>`)}
    ${row('claude', 'Claude', c.state, c.load != null ? `Скачиваю Claude Code с сайта Anthropic: ${c.load}%. Это нужно один раз.` : c.trying ? 'Проверяю токен: задаю Claude короткий вопрос.' : c.waiting ? page : c.state === 'in' ? `${c.token ? 'Подключено по токену. ' : ''}${c.plan ? `Вход выполнен, план ${PLAN[c.plan] ?? c.plan}. ` : ''}${c.limit ? `Лимит исчерпан, откроется ${c.limit}.` : ready('claude')}${c.why ? ' ' + c.why : ''}` : c.state === '' ? 'Проверяю' : c.why || (c.have ? 'Для подписки Pro, Max или Ultra. Откроется страница Claude.' : 'Для подписки Pro, Max или Ultra. Claude отвечает через программу Anthropic, Claude Code: Кира скачает её сама, около 130 МБ, на диске она займёт около 330 МБ.'),
      () => start(c.best, 'Claude Haiku 5.5 по подписке'), c.token && html`<button class="btn s" onClick=${forget}>Отключить токен</button>`)}
    ${c.tokens && !(c.token && c.state === 'in') && !c.trying && !c.waiting && c.load == null && (tok === null ? html`<div class="tok"><button class="textlink sm" onClick=${() => setTok('')}>${c.token ? 'Вставить новый токен' : 'Подключить Claude по токену'}</button></div>`
      : html`<form class="tok" onSubmit=${paste}><p class="sm muted">Токен действует год. Получить его: на любом компьютере, где есть Claude Code, выполните <kbd>claude setup-token</kbd>, войдите в браузере и скопируйте строку, которая начинается с <kbd>sk-ant-oat01-</kbd>.</p>
        <div class="row"><input type="password" autocomplete="off" spellcheck="false" value=${tok} placeholder="sk-ant-oat01-…" aria-label="Токен Claude" onInput=${e => setTok(e.target.value)}/><button class="btn s on" disabled=${!tok.trim()}>Подключить</button><button type="button" class="btn s" onClick=${() => setTok(null)}>Отмена</button></div></form>`)}`;
}
/** Цвета и прозрачность окошка с ответом: видно сразу, сохраняется, когда отпустили. */
const INKS = ['#ffffff', '#1d1d1f', '#ffd60a', '#64d2ff', '#7ee787', '#ff9ecb'], PAPERS = ['#ffffff', '#000000', '#1f2937', '#0b3d91', '#14532d', '#5b1a4a'];
const LOOK = { caption_ink: 'ink', caption_paper: 'paper', caption_ink_alpha: 'ia', caption_paper_alpha: 'pa' };
function CaptionLook({ k }) {
  const of = k => ({ ink: k.caption_ink, paper: k.caption_paper, ia: k.caption_ink_alpha, pa: k.caption_paper_alpha }), [v, put] = useState(of(k)), mine = useRef({}); // mine — выбранное здесь, пока Кира его не сохранила: чужой ответ его не сбивает
  useEffect(() => { const now = of(k), m = mine.current; for (const x of Object.keys(m)) if (now[x] === m[x]) delete m[x]; put({ ...now, ...m }); }, [k.caption_ink, k.caption_paper, k.caption_ink_alpha, k.caption_paper_alpha]);
  const see = (key, x) => { mine.current[key] = x; put(o => ({ ...o, [key]: x })); }, keep = (name, x) => call('set', { key: name, value: x }).catch(e => { say(e); delete mine.current[LOOK[name]]; put({ ...of(k), ...mine.current }); });
  const color = (key, name, list, t) => html`<span class="sm">${t}</span><div class="dots2" role="group" aria-label=${t}><button class=${'btn s ' + (v[key] ? '' : 'tick')} aria-pressed=${!v[key]} onClick=${() => { see(key, ''); keep(name, ''); }}>Как у окна</button>${list.map(c => html`<button key=${c} class="c" style=${{ background: c }} title=${c} aria-label=${c} aria-pressed=${v[key] === c} onClick=${() => { see(key, c); keep(name, c); }}></button>`)}<input type="color" value=${v[key] || (key === 'ink' ? '#1d1d1f' : '#ffffff')} title="Свой цвет" aria-label=${'Свой цвет: ' + t.toLowerCase()} onInput=${e => see(key, e.target.value)} onChange=${e => keep(name, e.target.value)}/></div>`;
  const clear = (key, name, t, top) => html`<span class="sm">${t}<br/><span class="muted num">${100 - v[key]}%</span></span><input type="range" min="0" max=${top} step="5" value=${100 - v[key]} aria-label=${t} onInput=${e => see(key, 100 - e.target.value)} onChange=${e => keep(name, 100 - e.target.value)}/>`;
  const usual = !v.ink && !v.paper && v.ia === 100 && v.pa === 100;
  return html`<div class="look"><div class="sky"><div ...${captionLook(v)}><img class="logo" src="logo.png" alt=""/><p>Так будет выглядеть текст ответа.</p><span></span></div></div>
    <div class="line2">${color('ink', 'caption_ink', INKS, 'Цвет текста')}${clear('ia', 'caption_ink_alpha', 'Прозрачность текста', 80)}${color('paper', 'caption_paper', PAPERS, 'Цвет обложки')}${clear('pa', 'caption_paper_alpha', 'Прозрачность обложки', 100)}</div>
    <div class="row"><button class="btn s" onClick=${() => run('caption_try')}><${I} n="play"/>Показать на экране</button><button class="btn s" disabled=${usual} onClick=${async () => { for (const [n, x] of [['ink', ''], ['paper', ''], ['ia', 100], ['pa', 100]]) see(n, x); for (const [n, x] of [['caption_ink', ''], ['caption_paper', ''], ['caption_ink_alpha', 100], ['caption_paper_alpha', 100]]) await keep(n, x); }}>Вернуть обычный вид</button></div></div>`;
}
/** Окно переводится целиком, поэтому открывается заново — на том же разделе. */
const speak = async v => { if (await run('set', { key: 'ui_lang', value: v }) === undefined) return; shell('tongue'); location.hash = 'settings'; location.reload(); };
function Settings({ s, go }) {
  const k = s.cfg, [c, load] = useOnce('choices', [s.found, s.lists, k.light_file, k.light, k.easy, k.api, k.cli, k.hard]), [name, setName] = useState(s.name);
  useEffect(() => setName(s.name), [s.name]);
  const set = (key, value) => run('set', { key, value }).then(load);
  const access = useAccess(s.mic?.level > 0), named = (list, v) => list.find(x => x.id === v)?.name.replace(/ \(.*/, '');
  if (!c) return html`<div class="wrap" style="max-width:720px"><${Wait} t="Открываю настройки"/></div>`;
  const heard = s.mic?.last;
  return html`<div class="wrap" style="max-width:720px;gap:30px"><${Group} t="Оформление"><div class="set tall"><${Themes} value=${k.theme} onChange=${v => set('theme', v)}/></div><//>
    <${Group} t="Язык">
      <${Row} t="Язык программы" d="Окно, меню и сообщения."><${Seg} value=${k.ui_lang} options=${[['ru', 'Русский'], ['en', 'English']]} onChange=${v => v !== k.ui_lang && speak(v)}/><//>
      <${Row} t="Язык разговора" d="«Как обратились» — отвечает на том языке, на котором вы говорите. Можно попросить и голосом: «говори по-английски»."><${Seg} value=${k.talk_lang} options=${[['auto', 'Как обратились'], ['ru', 'Русский'], ['en', 'English']]} onChange=${v => set('talk_lang', v)}/><//><//>
    <${Group} t="Голос">
      <${Row} t="Имя" d="На него помощник откликается."><form class="row" onSubmit=${e => { e.preventDefault(); set('name', name); }}><input type="text" value=${name} aria-label="Имя" onInput=${e => setName(e.target.value)}/><button class="btn" disabled=${name.trim() === s.name}>Сохранить</button></form><//>
      <${Row} t="Микрофон" d=${s.mic?.silent ? 'Приходит полная тишина. Выберите другой.' : heard ? `Слышу: «${heard.text}»${heard.named ? '. Имя узнала.' : '. Имени в этой фразе нет.'}` : 'Скажите что-нибудь: услышанное появится здесь.'}><div class="col"><${Pick} label="Микрофон" value=${c.mic_now} list=${[{ id: '', name: (WIN ? 'Как в Windows' : 'Как в системе') + (c.mic_default ? `: ${c.mic_default}` : '') }, ...c.mics.map(m => ({ id: m, name: m }))]} onChange=${v => set('microphone', v)}/><${Bar} v=${(s.mic?.level ?? 0) * 300} tone="" label="Громкость"/></div><//>
      <${Row} t="Отвечать вслух"><${Sw} on=${k.speak} label="Отвечать вслух" onChange=${v => set('speak', v)}/><//>
      <${Row} t="Текст ответа на экране" d="«Когда не слышно» — если Кира отвечает молча или звук выключен."><${Seg} value=${k.caption} options=${[['auto', 'Когда не слышно'], ['always', 'Всегда'], ['off', 'Никогда']]} onChange=${v => set('caption', v)}/><//>
      ${k.caption !== 'off' && html`<${Row} t="Где показывать текст" d="Окошко можно перетащить мышью: оно запомнит место."><${Seg} value=${k.caption_at === 'own' && !k.caption_spot ? 'top' : k.caption_at} options=${[['top', 'Вверху экрана'], ['bottom', 'Внизу экрана'], ...k.caption_spot ? [['own', 'Своё место']] : []]} onChange=${v => set('caption_at', v)}/><//>
      <${Row} tall t="Вид текста"><${CaptionLook} k=${k}/><//>`}
      <${Row} t="Русский голос" d="Им Кира читает русские ответы."><div class="row" style="flex-wrap:nowrap"><${Pick} label="Русский голос" value=${k.voice} list=${c.voices} onChange=${v => set('voice', v)}/><button class="btn ic" title="Послушать" aria-label="Послушать" onClick=${() => run('sample')}><${I} n="play"/></button></div><//>
      <${Row} t="Английский голос" d=${c.en_have ? 'Им Кира читает английские ответы и английские фразы внутри русских.' : 'Им Кира читает английские ответы и английские фразы внутри русских. Скачается один раз, около 350 МБ.'}><div class="row" style="flex-wrap:nowrap"><${Pick} label="Английский голос" value=${k.voice_en} list=${c.voices_en} onChange=${v => set('voice_en', v)}/><button class="btn ic" title="Послушать английский" aria-label="Послушать английский" onClick=${() => run('sample', { lang: 'en' })}><${I} n="play"/></button></div><//>
      <${Row} tall t="Ударения" d="Если Кира ставит ударение неверно, напишите слово и выделите ударную букву большой: понялА. Можно и голосом: «ударение в слове поняла на последний слог»."><${Stress} run=${run}/><//>
      <${Row} t="Скорость речи" d=${k.speed === 1 ? 'Обычная' : num(k.speed, 1) + ' от обычной'}><input type="range" min="0.7" max="1.6" step="0.1" value=${k.speed} aria-label="Скорость речи" onChange=${e => set('speed', +e.target.value)}/><//><//>
    <${Group} t="Модели">
      <${Row} t="Голосовые команды" d=${s.cli?.key ? `Просьбы и текст окон уходят в интернет, ${s.cli.name}. Оплата по вашему ключу.` : s.cli ? `Просьбы и текст окон уходят в ${s.cli.whose} и входят в вашу подписку.` : 'Лучше маленькая модель на видеокарте: ответ начинается сразу.'}><${Pick} label="Голосовые команды" value=${c.easy_now} list=${c.easy} onChange=${async v => await online(s, 'easy', v, named(c.easy, v)) && set('easy', v)}/><//>
      <${Power} k=${k} c=${c} set=${set}/>
      <${Row} t="Трудные задачи" d="Когда просите «подумай как следует» или первая модель не справилась."><${Pick} label="Трудные задачи" value=${c.hard_now} list=${c.hard} onChange=${async v => await online(s, 'hard', v, named(c.hard, v)) && set('hard', v)}/><//>
      <${Power} k=${k} c=${c} set=${set} hard/>
      ${k.cloud?.length > 0 && html`<${Row} t="Разрешено отправлять" d=${k.cloud.map(c => ({ files: 'отрывки файлов', selection: 'выделенный текст', sight: 'снимки окон' })[c.split(':')[0]] + ' — ' + (CLOUD[c.split(':')[1]] ?? 'модель в интернете')).join(', ') + '.'}><button class="btn" onClick=${() => set('cloud', false)}>Отозвать</button><//>`}
      <${Row} t="Обычный контекст" d="Для моделей, у которых вы не выбрали свой."><${Pick} label="Обычный контекст" value=${String(k.context)} list=${[4096, 8192, 16384, 32768, 65536, 131072, 262144].map(x => ({ id: String(x), name: kctx(x) + ' токенов' }))} onChange=${v => set('context', +v)}/><//>
      ${(s.strata || k.autoload) && html`<${Row} t="Загружать модель Strata самой" d="Если Strata открыта, а модели в памяти нет."><${Sw} on=${k.autoload} label="Загружать модель Strata" onChange=${v => set('autoload', v)}/><//>`}<//>
    <${Group} t="Модели по подписке" note="Отдельный ключ и оплата не нужны, расходуется лимит вашей подписки. Просьбы и текст окон уходят в интернет, только когда вы выбрали такую модель."><${Subs} s=${s} go=${go}/><//>
    <${Group} t="Модели через интернет" note="Ключи хранятся на этом компьютере в зашифрованном виде. Пока вы не выбрали такую модель выше, в интернет ничего не уходит."><${Providers} s=${s} go=${go}/><//>
    <${Group} t="Кружок" note="Кружок можно перетащить. Щелчок — слушать или остановить, двойной — открыть это окно, правая кнопка — меню.">
      <${Row} tall t="На экране"><${Tiles} value=${k.orb} onChange=${v => set('orb', v).then(() => shell('orb_changed'))}/><//>
      <${Row} t="Размер"><${Seg} value=${k.orb_size} options=${[['s', 'Маленький'], ['m', 'Средний'], ['l', 'Большой']]} onChange=${v => set('orb_size', v).then(() => shell('orb_changed'))}/><//><//>
    ${access && html`<${Group} t="Разрешения Mac"><${AccessRows} a=${access}/><//>`}
    <${Group} t="Работа">
      <${Row} t="Останавливаться, если я взял мышь" d="Толчок стола не считается. «Отмена» и Esc дважды работают всегда."><${Sw} on=${k.mouse_stops} label="Останавливаться от мыши" onChange=${v => set('mouse_stops', v)}/><//>
      <${Row} t="Записывать слова просьб в журнал" d="Помогает разобраться в ошибке. Чужие разговоры не пишутся никогда."><${Sw} on=${k.log_requests} label="Записывать слова" onChange=${v => set('log_requests', v)}/><//><//>
    <${Group} t="Проверка" note=${`Версия ${s.version}. Значки — из Strata (MIT), движок моделей — llama.cpp (MIT).`}><${Row} t="Всё ли работает" d="Микрофон, голос, модель и доступ к окнам."><div class="row"><button class="btn" onClick=${() => run('open_log')}>Папка журнала</button><button class="btn on" disabled=${s.checks.busy} onClick=${() => run('check')}>${s.checks.busy ? html`<${Spin}/>Проверяю` : 'Проверить'}</button></div><//>
      ${s.checks.rows.map(r => html`<div key=${r.what} class="set" style="grid-template-columns:auto 150px 1fr;gap:10px"><span class=${'dot ' + (r.ok ? 'ok' : 'bad')}></span><b>${r.what}</b><span class="muted" style="justify-self:start">${r.note}</span></div>`)}<//></div>`;
}

const PAGES = { kira: ['mic', 'Кира', Kira], chat: ['chat', 'Чат с моделью', Chat], extras: ['skills', 'Возможности', Extras], models: ['models', 'Модели', Models], downloads: ['download', 'Загрузки', Downloads], monitor: ['activity', 'Монитор', MonitorPage], guard: ['shield-net', 'AI Connection Guard', GuardPage], settings: ['settings', 'Настройки', Settings], help: ['info', 'Помощь', Help], update: ['refresh', 'Обновление', UpdatePage], donate: ['usdt', 'Donations', Donate] };
/** Разрешения Mac: без них Кира не читает окна и не слышит. */
const ACCESS = [['microphone', 'mic', 'Микрофон', 'Чтобы слышать вас.'], ['windows', 'computer', 'Универсальный доступ', 'Чтобы читать окна, нажимать кнопки и печатать.'], ['screen', 'image', 'Запись экрана', 'Для вопросов по картинке. После включения откройте Киру заново.']];
/** heard — микрофон уже присылает звук: значит, разрешён, что бы ни отвечала система. */
function useAccess(heard) {
  const [a, set] = useState(null);
  useEffect(() => { if (!MAC) return; let live = true; const f = () => shell('access').then(v => live && set(v)).catch(() => {}); f(); const t = setInterval(f, 2000); return () => { live = false; clearInterval(t); }; }, []);
  const ear = useRef(false); ear.current ||= heard;
  return a && { ...a, microphone: a.microphone || ear.current };
}
const AccessRows = ({ a, only }) => ACCESS.filter(([id]) => !only || !a[id]).map(([id, icon, t, d]) => html`<div key=${id} class="set"><div class="row" style="flex-wrap:nowrap"><span class=${'ico' + (a[id] ? ' on' : '')}><${I} n=${icon}/></span><div><h3>${t}</h3><p class="sm muted">${d}</p></div></div><div>${a[id] ? html`<span class="badge ok">Разрешено</span>` : html`<div class="row">${a.refused && id === 'microphone' && html`<button class="btn" title="Кира забудет прежний ответ, откроется заново и спросит ещё раз" onClick=${() => shell('ask_access', { what: 'again' })}>Спросить заново</button>`}<button class="btn on" onClick=${() => shell('ask_access', { what: id })}>Разрешить</button></div>`}</div></div>`);
function Minis() {
  const [m] = usePoll('monitor', 1500); if (!m) return null;
  const n = m.now, g = n.gpus[0], disk = m.past.at(-1)?.disk, row = (t, v, hint) => html`<div title=${hint}><span>${t}</span><${Bar} v=${v ?? 0} label=${t}/><em>${v == null ? '—' : num(v) + '%'}</em></div>`;
  return html`<div class="minis">${row('Видеокарта', g?.load, 'Насколько видеокарта занята работой')}${row('Видеопамять', g?.used != null ? g.used / g.vram * 100 : null, 'Сколько памяти видеокарты занято: там лежит модель')}${row('ОЗУ', n.ram ? n.ram_used / n.ram * 100 : null, 'Сколько оперативной памяти занято')}${row('Диск', disk, 'Насколько занят самый загруженный диск')}</div>`;
}
function App() {
  const [s] = usePoll('state', 700), [page, setPage] = useState(location.hash.slice(1) in PAGES ? location.hash.slice(1) : 'kira'), [toast, setToast] = useState(''), [quiz, setQuiz] = useState(null), [later, setLater] = useState(false), [bug, setBug] = useState(false);
  askSet = setQuiz;
  useTheme(s?.cfg.theme);
  toastSet = setToast;
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(''), 6000); return () => clearTimeout(t); }, [toast]);
  useEffect(() => { const off = listen('page', p => p in PAGES && setPage(p)); const h = () => { const p = location.hash.slice(1); if (p in PAGES) setPage(p); }; addEventListener('hashchange', h); return () => { off.then(f => f()); removeEventListener('hashchange', h); }; }, []);
  useEffect(() => { setToast(''); call('page', { id: page }).catch(() => {}); }, [page]);
  // Остальные разделы готовим заранее: они откроются сразу.
  useEffect(() => { if (s) fetchAll(['extras', 'choices', 'providers', 'models', 'monitor']); }, [!s]);
  // Кира спрашивает, что написано в её собственном окне.
  useEffect(() => { if (s?.look) call('looked', { id: s.look, text: `Открыт раздел «${tr(PAGES[page][1])}».\n${document.querySelector('.main')?.innerText ?? ''}\n\nСлева в окне: ${document.querySelector('.side')?.innerText.replace(/\n+/g, ', ') ?? ''}` }).catch(() => {}); }, [s?.look]);
  if (!s) return html`<div class="start" role="status"><${Spin}/><span>Кира запускается</span></div>`;
  const [, title, Page] = PAGES[page], main = s.slots.filter(x => x.state !== 'failed').sort((a, b) => a.light - b.light)[0], jobs = s.jobs.filter(j => ['run', 'check'].includes(j.state)), c = s.chat;
  const cctx = s.slots.find(x => x.name === c.model)?.ctx ?? 0, full = page === 'kira' || page === 'chat';
  return html`<div class="app"><nav class="side" aria-label="Разделы"><div class="brand"><i></i><span>${s.name}</span></div>
      ${Object.entries(PAGES).filter(([id]) => id !== 'downloads' || page === id || s.jobs.length > 0).map(([id, [icon, t]]) => html`<button key=${id} class="nav" title=${id === 'guard' ? tr(t) + ': ' + tr(s.guard.text) : t} aria-current=${page === id ? 'page' : null} onClick=${() => setPage(id)}>${icon === 'usdt' ? html`<img class="i" src="coins/usdt.svg" alt=""/>` : html`<${I} n=${icon}/>`}<span>${t}</span>${id === 'guard' && html`<span class="n" title=${s.guard.text}><${Mark} g=${s.guard}/></span>`}${id === 'update' && html`<${UpdateMark}/>`}${id === 'extras' && !s.cfg.toured && html`<span class="dot new n" title="Новое"></span>`}${id === 'downloads' && jobs.length > 0 && html`<span class="badge ok n">${Math.floor(jobs.reduce((a, j) => a + j.got, 0) / jobs.reduce((a, j) => a + j.size, 0) * 100)}%</span>`}</button>`)}
      <div class="grow"></div><button class="nav" onClick=${() => setBug(true)}><${I} n="warning"/><span>Сообщить о баге</span></button><${Minis}/><button class="chip" onClick=${() => setPage('models')}><span class=${'dot ' + (main?.state === 'ready' || (!main && s.cli && !s.cli.limit && !s.cli.out) ? 'ok' : main ? 'busy' : '')} style="grid-column:1"></span><b>${main?.name ?? s.cli?.name ?? 'Модель не запущена'}</b><span>${!main && s.cli ? (s.cli.out ? 'нужно войти' : s.cli.limit ? 'лимит исчерпан' : s.cli.key ? 'через интернет, по ключу' : 'по подписке') : main ? (main.state === 'ready' ? `контекст ${kctx(main.ctx)}${main.speed?.write_tps >= 1 ? ` · ${num(main.speed.write_tps, main.speed.write_tps < 10 ? 1 : 0)} т/с` : ''}` : main.state === 'starting' ? `загружается · ${clock(main.since)}` : 'выгружается') : 'Выбрать модель'}</span>${main && main.state !== 'ready' && html`<${Bar} v=${0} tone="wait" label="Загрузка модели"/>`}</button></nav>
    <main class="main"><header class="head"><h1>${page === 'kira' ? s.name : title}</h1>${page === 'kira' && s.shown.lines.length > 0 && html`<span class=${'badge ' + (s.muted ? '' : { listen: 'ok', error: 'bad' }[s.shown.state] ?? '')} role="status">${s.muted ? 'Микрофон выключен' : s.shown.status}</span>`}
      <div class="r">${page === 'kira' && s.shown.lines.length > 0 && html`<button class="btn s" disabled=${s.busy} title="Убрать разговор с экрана и из памяти модели" onClick=${() => run('clear')}><${I} n="trash"/>Очистить чат</button>`}${page === 'chat' && html`${c.speed && html`<span class="sm muted num" title="Скорость ответа · чтения запроса · заполнение контекста">${num(c.speed.write_tps, 1)} токенов/с · чтение ${num(c.speed.read_tps)} · ${num(c.speed.prompt + c.speed.written)} из ${kctx(cctx)}${cctx ? ` (${num((c.speed.prompt + c.speed.written) / cctx * 100)}%)` : ''}</span>`}${c.model && html`<span class="badge">${c.model}</span>`}<button class="btn s" disabled=${c.busy || !c.log.length} onClick=${() => run('chat_clear')}><${I} n="new-chat"/>Новый чат</button>`}</div></header>
      ${full ? html`<${Page} s=${s} go=${setPage}/>` : html`<div class="body" key=${page}><${Page} s=${s} go=${setPage} run=${run}/></div>`}</main>
    ${s.guard.greet && !later && !quiz && !['guard', 'help', 'donate'].includes(page) && html`<${Greet} close=${() => setLater(true)} go=${setPage}/>`}
    ${bug && html`<${Report} close=${() => setBug(false)}/>`}
    ${quiz && html`<${Sure} q=${quiz} close=${() => setQuiz(null)}/>`}
    ${toast && html`<div class="toast" role="alert">${toast}</div>`}</div>`;
}
render(html`<${App}/>`, document.getElementById('app'));
