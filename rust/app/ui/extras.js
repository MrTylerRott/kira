import { html, useState, useEffect, call, usePoll, I, Bar, Seg, Sw, Spin, Wait, pick as choose, gb, num, day, EN } from './lib.js';

const Drop = ({ label, onClick }) => html`<button class="btn ic s" title=${label} aria-label=${label} onClick=${onClick}><${I} n="x"/></button>`;
const Item = ({ children, drop, label }) => html`<div class="it"><div>${children}</div>${drop && html`<${Drop} label=${label} onClick=${drop}/>`}</div>`;
/** Строка ввода с кнопкой: добавилось — очищается, ошибка — остаётся. */
function Add({ hint, button = 'Добавить', send }) {
  const [t, setT] = useState('');
  return html`<form class="add" onSubmit=${async e => { e.preventDefault(); if (t.trim() && await send(t.trim()) !== undefined) setT(''); }}><input type="text" value=${t} placeholder=${hint} aria-label=${hint} onInput=${e => setT(e.target.value)}/><button class="btn" disabled=${!t.trim()}>${button}</button></form>`;
}

function Editor({ own, run, close }) {
  const [phrase, setPhrase] = useState(own?.phrase ?? ''), [steps, setSteps] = useState(own?.steps.length ? own.steps : [{ kind: 'say', text: '' }]);
  const put = (i, text) => setSteps(steps.map((s, j) => j === i ? { ...s, text } : s)), pick = async cmd => { const p = await choose(cmd); if (p) setSteps([...steps.filter(s => s.text), { kind: 'path', text: p }]); };
  const save = async e => { e.preventDefault(); if (await run('own_save', { id: own?.id, phrase, steps }) !== undefined) close(); };
  return html`<form class="edit" onSubmit=${save}><label class="col" style="gap:6px"><span class="cap">Что сказать</span><input type="text" value=${phrase} placeholder="Начинаем работу" onInput=${e => setPhrase(e.target.value)}/></label>
    <div class="col" style="gap:6px"><span class="cap">Что сделать, по порядку</span>${steps.map((s, i) => html`<div key=${i} class="step"><span class="num muted">${i + 1}</span>${s.kind === 'path' ? html`<div class="path" data-raw>${s.text}</div>` : html`<input type="text" value=${s.text} aria-label=${'Шаг ' + (i + 1)} placeholder=${['открой Хром', 'открой почту', 'поставь громкость 30'][i % 3]} onInput=${e => put(i, e.target.value)}/>`}<${Drop} label=${'Убрать шаг ' + (i + 1)} onClick=${e => { e.preventDefault(); setSteps(steps.filter((_, j) => j !== i)); }}/></div>`)}
      <div class="row"><button type="button" class="btn s" onClick=${() => setSteps([...steps, { kind: 'say', text: '' }])}><${I} n="plus"/>Команда</button><button type="button" class="btn s" onClick=${() => pick('pick_folder')}><${I} n="folder"/>Папка</button><button type="button" class="btn s" onClick=${() => pick('pick_file')}><${I} n="file"/>Файл или программа</button></div>
      <span class="xs muted">Команда — это любая фраза, которую Кира понимает: «открой Телеграм», «поставь громкость 30», «открой сайт ozon.ru».</span></div>
    <div class="row"><button class="btn on" disabled=${!phrase.trim() || !steps.some(s => s.text.trim())}>Сохранить</button><button type="button" class="btn" onClick=${close}>Отмена</button></div></form>`;
}
function Own({ x, run }) {
  const [edit, setEdit] = useState(null);
  if (edit !== null) return html`<${Editor} own=${x.own.find(o => o.id === edit)} run=${run} close=${() => setEdit(null)}/>`;
  return html`${x.own.map(o => html`<div key=${o.id} class="it"><button class="link" onClick=${() => setEdit(o.id)}><b data-raw>${o.phrase}</b><span class="sm muted" data-raw>${o.steps.map(s => s.kind === 'path' ? s.text.split(/[\\/]/).filter(Boolean).pop() : s.text).join(' → ')}</span></button><${Drop} label=${'Удалить команду ' + o.phrase} onClick=${() => run('own_drop', { id: o.id })}/></div>`)}<div><button class="btn on s" onClick=${() => setEdit(0)}><${I} n="plus"/>Новая команда</button></div>`;
}

function Docs({ x, run }) {
  const { folders, look: l } = x.docs;
  return html`${folders.map(f => html`<${Item} key=${f} label=${'Не искать в ' + f} drop=${() => run('docs_drop', { path: f })}><span class="wrapany" data-raw>${f}</span><//>`)}
    <div class="row"><button class="btn s ${folders.length ? '' : 'on'}" onClick=${async () => { const p = await choose('pick_folder'); if (p) run('docs_add', { path: p }); }}><${I} n="folder-plus"/>Добавить папку</button>${folders.length > 0 && html`<button class="btn s" disabled=${l.busy} onClick=${() => run('docs_read')}>${l.busy ? html`<${Spin}/>` : html`<${I} n="refresh"/>`}${l.busy ? 'Читаю' : 'Обновить'}</button>`}</div>
    ${l.busy ? html`<div class="col" style="gap:6px"><${Bar} v=${l.total ? l.done / l.total * 100 : 0} tone=${l.total ? '' : 'wait'} label="Чтение файлов"/><span class="xs muted num">${l.total ? `Прочитано ${num(l.done)} из ${num(l.total)}` : 'Смотрю папки'}</span></div>` : folders.length > 0 && l.at > 0 && html`<p class="xs muted">Файлов: ${num(l.files)}${l.failed ? `, из них без текста: ${num(l.failed)}` : ''}. Понимаю Word, Excel, PowerPoint, PDF, текст, книги и веб-страницы. Новое замечаю сама раз в двадцать минут.${l.full ? ' Файлов слишком много: прочитаны не все.' : ''}</p>`}`;
}

function Sight({ x, run, go }) {
  const s = x.sight, j = s.job;
  if (s.cloud) return html`<p class="sm muted">Снимки разбирает ${s.cloud} через интернет. Перед первым снимком Кира спросит разрешения.</p>`;
  if (s.works) return html`<p class="sm muted">Работает: снимки разбирает ${s.model} на этом компьютере.</p>`;
  if (s.have) return html`<p class="sm muted">Файл зрения на месте. Заработает, как только запустится модель для голосовых команд.</p>`;
  if (j) return html`<div class="col" style="gap:6px"><${Bar} v=${j.size ? j.got / j.size * 100 : 0} tone="" label="Скачано"/><div class="row"><span class="xs muted num grow">${j.state === 'check' ? 'Проверяю файл' : `${gb(j.got)} из ${gb(j.size)}`}${j.why ? '. ' + j.why : ''}</span><button class="btn s" onClick=${() => ['run', 'check'].includes(j.state) ? go('downloads') : run('resume', { id: j.id })}>${['run', 'check'].includes(j.state) ? 'К загрузкам' : 'Продолжить'}</button></div></div>`;
  return s.size ? html`<div class="row"><span class="sm muted grow">Чтобы модель ${s.model} видела, нужен ещё один файл. Он загрузится один раз.</span><button class="btn s on" onClick=${() => run('sight_get')}><${I} n="download"/>Загрузить, ${gb(s.size)}</button></div>` : html`<div class="row"><span class="sm muted grow">Для модели ${s.model} файла зрения нет. Выберите для голосовых команд Qwen3.5-4B.</span><button class="btn s" onClick=${() => go('settings')}>К настройкам</button></div>`;
}

function Owner({ x, run }) {
  const o = x.owner, n = o.learned;
  if (n !== null && n !== undefined) return html`<div class="lesson"><span class="xs muted">Прочитайте вслух, фраза ${n + 1} из ${o.need}</span><p data-raw>${(EN ? o.read_en : o.read)[n]}</p><div class="dots" role="progressbar" aria-valuenow=${n} aria-valuemax=${o.need} aria-label="Записано фраз">${o.read.map((_, i) => html`<i key=${i} class=${i < n ? 'on' : ''}></i>`)}</div>${o.note && html`<span class="sm err" role="status">${o.note}</span>`}<button class="btn s" onClick=${() => run('owner_learn', { on: false })}>Прекратить</button></div>`;
  return html`${o.note && html`<p class="sm muted" role="status">${o.note}</p>`}
    ${o.known ? html`<div class="row"><span class="sm grow">Голос записан ${day(o.at)}.${o.last ? ` Последняя фраза: ${o.last.mine ? 'ваш голос' : 'чужой голос'}, похожесть ${num(o.last.score * 100)}%.` : ''}</span><button class="btn s" onClick=${() => run('owner_learn', { on: true })}>Записать заново</button><button class="btn s no" onClick=${() => run('owner_forget')}>Удалить</button></div>
      <div class="row"><span class="sm muted grow">Если не узнаёт вас, сделайте мягче. Если слушается чужих — строже.</span><${Seg} value=${o.level} options=${[['s', 'Мягко'], ['m', 'Обычно'], ['l', 'Строго']]} onChange=${v => run('set', { key: 'owner_level', value: v })}/></div>`
      : html`<div class="row"><span class="sm muted grow">Хранится только отпечаток голоса, без записи звука, и только на этом компьютере.</span><button class="btn s on" disabled=${!o.mic} onClick=${() => run('owner_learn', { on: true })}><${I} n="mic"/>Записать мой голос</button></div>`}`;
}

const PANEL = {
  commands: Own, files: Docs, sight: Sight, owner: Owner,
  reminders: ({ x, run }) => html`${x.reminders.map(r => html`<${Item} key=${r.id} label="Удалить напоминание" drop=${() => run('remind_drop', { id: r.id })}>${r.text}<//>`)}<${Add} hint="Завтра в 9 позвонить маме" send=${t => run('remind_add', { text: t })}/>`,
  memory: ({ x, run }) => html`${x.facts.slice().reverse().map(f => html`<${Item} key=${f.id} label="Забыть" drop=${() => run('fact_drop', { id: f.id })}><span data-raw>${f.text}</span><//>`)}<${Add} hint="Например: меня зовут Иван" send=${t => run('fact_add', { text: t })}/><div><button class="btn s" onClick=${async () => { const p = await choose('pick_folder'); if (p) run('fact_add', { text: 'Рабочая папка: ' + p }); }}><${I} n="folder"/>Запомнить рабочую папку</button></div><p class="xs muted">Записи хранятся на этом компьютере. Если просьбы выполняет модель в интернете, например Claude, она видит и эти записи.</p>`,
  game: ({ x, run }) => html`<div class="row"><span class="sm muted grow">Игру на весь экран Кира замечает сама. ${/Mac/.test(navigator.platform) ? '' : 'Модель Strata тоже выгружается и потом возвращается.'}</span><button class="btn s ${x.game.resting ? 'on' : ''}" onClick=${() => run('game', { on: !x.game.resting })}>${x.game.resting ? 'Вернуть модель' : 'Включить сейчас'}</button></div>`,
  undo: ({ x }) => x.undo.length ? html`<span class="cap">Можно вернуть</span>${x.undo.slice(0, 5).map(([t, w], i) => html`<${Item} key=${i}><b data-raw>${t}</b><span class="sm muted">${w.join(', ')}</span><//>`)}<p class="xs muted">Щелчки, отправленные сообщения и несохранённое в закрытом окне вернуть нельзя.</p>` : html`<p class="xs muted">Здесь появятся последние действия Киры. Щелчки, отправленные сообщения и несохранённое в закрытом окне вернуть нельзя.</p>`,
  dictation: () => html`<p class="xs muted">Щёлкните туда, где печатать, и скажите «начни диктовку». В чатах новый абзац не отправляет сообщение. Через три минуты тишины диктовка закончится сама.</p>`,
  selection: () => html`<p class="xs muted">В редактируемом поле новый текст встаёт на место выделенного, на веб-странице попадает в буфер обмена. Ответ на письмо всегда попадает в буфер: само письмо останется целым.</p>`,
};

/** Возможности: каждая выключена, пока её не включат. */
export function Extras({ s, go, run }) {
  const [x, set] = usePoll('extras', 1000), [open, setOpen] = useState(null);
  useEffect(() => { if (!s.cfg.toured) call('set', { key: 'toured', value: true }).catch(() => {}); }, []);
  const [hope, setHope] = useState({}); // переключатель сдвигается сразу, ядро догоняет
  if (!x) return html`<div class="wrap" style="max-width:760px"><${Wait} t="Открываю возможности" rows=${4}/></div>`;
  const act = async (cmd, args) => { const r = await run(cmd, args); call('extras').then(set).catch(() => {}); return r; };
  const turn = async (i, on) => { setHope(h => ({ ...h, [i.id]: on })); setOpen(on ? i.id : open === i.id ? null : open);
    await run('extra', { id: i.id, on }); await call('extras').then(set).catch(() => {}); setHope(({ [i.id]: _, ...h }) => h); };
  const list = x.list.map(i => i.id in hope ? { ...i, on: hope[i.id] } : i), n = list.filter(i => i.on).length;
  return html`<div class="wrap" style="max-width:760px"><p class="muted">Включите то, что пригодится. ${n ? `Сейчас включено ${n} из ${x.list.length}.` : 'Пока всё выключено.'} Если попросить Киру о том, что выключено, она предложит включить.</p>
    <div class="list">${list.map(i => { const on = open === i.id, P = PANEL[i.id], toggle = () => setOpen(on ? null : i.id); return html`<section class="m x" key=${i.id} aria-label=${i.title}>
      <div class="top"><span class=${'ico' + (i.on ? ' on' : '')}><${I} n=${i.icon}/></span><button class="link" aria-expanded=${on} onClick=${toggle}><b>${i.title}</b><span class="sm muted">${i.about}</span></button><${Sw} on=${i.on} label=${i.title} onChange=${v => turn(i, v)}/></div>
      ${on && html`<div class="more"><div class="says">${i.say.map(t => html`<span key=${t}>«${t}»</span>`)}</div>${i.on ? html`<${P} x=${x} run=${act} go=${go}/>` : i.needs && html`<p class="sm muted">${i.needs}</p>`}</div>`}</section>`; })}</div><${Misses} x=${x} run=${act}/></div>`;
}

/** Просьбы, про которые сказали «сделала не то». Лежат только здесь; отправить их может лишь сам человек. */
function Misses({ x, run }) {
  const [text, setText] = useState(null), [note, setNote] = useState('');
  if (!x.misses) return null;
  const show = async () => setText(text === null ? (await run('misses'))?.text ?? null : null);
  const copy = async () => { const t = (await run('misses'))?.text; try { await navigator.clipboard.writeText(t); setNote('Скопировано.'); } catch { setText(t); setNote('Скопировать не вышло: выделите текст сами.'); } };
  return html`<section class="card"><b>Неудачные просьбы: ${num(x.misses)}</b><p class="sm muted">Вы отметили их словами «ты сделала не то» или кнопкой под ответом. Записи хранятся только на этом компьютере. Их можно скопировать и прислать разработчику.</p>
    <div class="row"><button class="btn" aria-expanded=${text !== null} onClick=${show}>${text === null ? 'Показать' : 'Скрыть'}</button><button class="btn" onClick=${copy}>Скопировать</button><button class="btn" onClick=${async () => { await run('misses_clear'); setText(null); }}>Удалить все</button>${note && html`<span class="sm muted" role="status">${note}</span>`}</div>
    ${text !== null && html`<pre class="misses" data-raw>${text}</pre>`}</section>`;
}

/** Ударения, которые поправил человек. */
export function Stress({ run }) {
  const [x, set] = usePoll('extras', 3000), go = async (cmd, a) => { const v = await run(cmd, a); if (v !== undefined) call('extras').then(set).catch(() => {}); return v; };
  return html`<div class="col">${(x?.stress ?? []).map(w => html`<${Item} key=${w.word} label="Забыть ударение" drop=${() => go('stress_drop', { word: w.word })}><span data-raw>${w.look}</span><//>`)}<${Add} hint="понялА" send=${t => go('stress_add', { text: t })}/></div>`;
}
