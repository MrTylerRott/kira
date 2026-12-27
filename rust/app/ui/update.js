import { html, useState, useEffect, useRef, call, shell, useUpdate, at, I, Bar, Spin } from './lib.js';

/** Что показать у пункта «Обновление»: единичка — есть новая версия, проценты — она скачивается. */
export function UpdateMark() {
  const u = useUpdate(); if (!u?.state) return null;
  return u.state === 'load' ? html`<span class="badge ok n">${u.done}%</span>` : html`<span class="one n" role="status" aria-label=${`Вышла версия ${u.version}`} title=${`Вышла версия ${u.version}`}>1</span>`;
}

export function UpdatePage({ s, run }) {
  const u = useUpdate(), [note, setNote] = useState(''), [busy, setBusy] = useState(false);
  const look = async () => { setBusy(true); setNote(''); try { const r = await shell('update_check'); setNote(r ? '' : 'У вас последняя версия.'); } catch (e) { setNote(String(e)); } setBusy(false); };
  const go = () => { setNote(''); shell('update_now').catch(e => setNote(String(e))); };
  const works = u?.state === 'load' || u?.state === 'install';
  return html`<div class="wrap" style="max-width:720px">
    <div class="card col">${u?.state ? html`<h2>${`Вышла версия ${u.version}`}</h2>
        ${u.notes && html`<div class="col" style="gap:6px"><span class="cap">Что нового</span>${u.notes.split('\n').filter(t => t.trim()).map((t, i) => html`<p key=${i} data-raw>${t}</p>`)}</div>`}
        ${u.state === 'load' && html`<${Bar} v=${u.done} tone="" label="Скачано"/>`}
        ${u.state === 'fail' && html`<p class="err" role="alert">${u.why}</p>`}
        <div class="row"><button class="btn on" disabled=${works} onClick=${go}>${works ? html`<${Spin}/>` : html`<${I} n="download"/>`}${u.state === 'load' ? `Скачивается ${u.done}%` : u.state === 'install' ? 'Устанавливается' : u.state === 'fail' ? 'Повторить обновление' : 'Обновить Киру'}</button><span class="sm muted">${works ? 'Кира откроется сама' : 'Кира скачает новую версию, проверит подпись и откроется заново.'}</span></div>`
      : html`<h2>${`У вас версия ${s.version}`}</h2><p>О новой Кира скажет сама: у этого пункта появится красная единичка.</p>
        <div class="row"><button class="btn on" disabled=${busy} onClick=${look}>${busy ? html`<${Spin}/>` : html`<${I} n="refresh"/>`}Проверить сейчас</button>${u?.checked > 0 && !note && html`<span class="sm muted">${`Последняя проверка: ${at(u.checked * 1000)}`}</span>`}</div>`}
      ${note && html`<p class="sm" role="status">${note}</p>`}</div>
    <div class="card col"><h3>Как это работает</h3><p class="sm muted">Кира проверяет обновления при запуске и четыре раза в сутки. Без вашего нажатия ничего не ставится. Настройки, память и модели при обновлении сохраняются.</p>
      <div class="row"><button class="btn s" onClick=${() => run('releases')}><${I} n="link"/>Все версии на GitHub</button></div></div></div>`;
}

/** Обращение об ошибке. Кира ничего не отправляет сама: открывает заполненную страницу GitHub. */
export function Report({ close }) {
  const [what, setWhat] = useState(''), [steps, setSteps] = useState(''), [log, setLog] = useState(''), [add, setAdd] = useState(true), [note, setNote] = useState(''), first = useRef();
  useEffect(() => { first.current?.focus(); call('report_log').then(setLog).catch(() => {}); }, []);
  const send = async e => { e.preventDefault(); setNote('');
    try {
      let copied = false; if (add && log) try { await navigator.clipboard.writeText(log); copied = true; } catch { /* скажем ниже */ }
      await call('report', { what, steps }); setNote(!add || !log ? 'Страница открыта в браузере. Проверьте текст и отправьте его там.' : copied ? 'Страница открыта в браузере. Журнал скопирован: вставьте его в поле Log и отправьте обращение.' : 'Страница открыта в браузере. Журнал скопировать не вышло: выделите его выше и вставьте в поле Log сами.');
    } catch (x) { setNote(String(x)); } };
  return html`<div class="veil" role="dialog" aria-modal="true" aria-label="Сообщить о баге" onKeyDown=${e => e.key === 'Escape' && close()}><form class="sure report" onSubmit=${send}>
    <h2>Сообщить о баге</h2><p class="sm muted">Обращения собираются на GitHub, их видят все. Кира откроет там заполненную страницу, а отправите её вы сами. Нужен бесплатный аккаунт GitHub: так туда не попадает спам.</p>
    <label class="col" style="gap:6px"><span class="cap">Что случилось</span><textarea ref=${first} rows="4" value=${what} placeholder="Например: Кира замолчала посреди ответа" onInput=${e => setWhat(e.target.value)}></textarea></label>
    <label class="col" style="gap:6px"><span class="cap">Как повторить, если знаете</span><textarea rows="3" value=${steps} placeholder="Например: спросить о погоде и подождать полминуты" onInput=${e => setSteps(e.target.value)}></textarea></label>
    <label class="row"><input type="checkbox" checked=${add} onChange=${e => setAdd(e.target.checked)}/><span>Скопировать журнал, чтобы приложить</span></label>
    ${add && log && html`<details><summary class="sm">Что в журнале</summary><p class="xs muted">Просьбы, ответы, имена файлов, адреса и ключи убраны. Прочитайте перед отправкой.</p><pre class="path" data-raw tabindex="0">${log}</pre></details>`}
    ${note && html`<p class="sm" role="status">${note}</p>`}
    <div class="row"><button class="btn on" disabled=${!what.trim()}><${I} n="link"/>Открыть страницу GitHub</button><button type="button" class="btn" onClick=${close}>Закрыть</button></div></form></div>`;
}
