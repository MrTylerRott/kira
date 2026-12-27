import { html, useState, useEffect, useRef, useOnce, call, fail, I, EN } from './lib.js';
import * as ru from './guide-text.js';
import * as en from './guide-text-en.js';

/** Инструкции написаны для Windows. На Mac те же шаги, но другие клавиши, файлы и названия. Полноту таблицы проверяет tools/guide_check.mjs. */
const MAC = [
  [/(?:Нажмите `Win\+X` и выберите|Press `Win\+X` and choose) \*\*(?:Терминал|Terminal)\*\* (?:или|or) \*\*Windows PowerShell\*\*\./, EN ? 'Open **Terminal**: press `Cmd+Space`, type “Terminal” and press Enter.' : 'Откройте **Терминал**: нажмите `Cmd+Пробел`, введите «Терминал» и нажмите Enter.'],
  [/`Ctrl\+/g, '`Cmd+'], ['`OllamaSetup.exe`', '`Ollama.dmg`'], ['LM Studio for Windows', 'LM Studio for macOS'],
  ['В ряду **macOS**, **Linux**, **Windows** должна быть выбрана **Windows**.', 'Справа над командой должна быть выбрана **macOS**.'], ['In the **macOS**, **Linux**, **Windows** row, **Windows** should be selected.', 'On the right above the command, **macOS** should be selected.'],
  ['Откройте скачанный файл и установите программу. Менять ничего не нужно.', 'Откройте скачанный файл и перетащите LM Studio в «Программы».'], ['Open the downloaded file and install the program. There is nothing to change.', 'Open the downloaded file and drag LM Studio to Applications.'],
  ['Откройте скачанный файл и установите программу. Кнопка обычно называется **Install**.', 'Откройте скачанный файл, перетащите Ollama в «Программы» и запустите её оттуда. Если она попросит разрешение добавить свою команду, разрешите.'], ['Open the downloaded file and install the program. The button is usually called **Install**.', 'Open the downloaded file, drag Ollama to Applications and start it from there. If it asks for permission to add its command, allow it.'],
  ['Советуют 16 ГБ памяти и видеокарту от 4 ГБ.', 'Нужен Mac с чипом Apple и macOS 14 или новее, советуют 16 ГБ памяти.'], ['16 GB of memory and a graphics card with 4 GB or more are recommended.', 'You need a Mac with an Apple chip and macOS 14 or newer, 16 GB of memory is recommended.'],
  ['Подойдёт Windows 10 22H2 и новее, права администратора не требуются.', 'Подойдёт Mac с чипом Apple и macOS 14 или новее.'], ['Windows 10 22H2 or newer will do, administrator rights are not required.', 'A Mac with an Apple chip and macOS 14 or newer will do.'],
  ['из меню «Пуск»', 'из папки «Программы»'], ['from the Start menu', 'from Applications'], ['вместе с Windows', 'вместе с Mac'], ['together with Windows', 'together with the Mac'],
];
const mac = x => typeof x === 'string' ? MAC.reduce((t, [a, b]) => t.replace(a, b), x) : typeof x === 'function' ? (...a) => mac(x(...a)) : Array.isArray(x) ? x.map(mac) : x && typeof x === 'object' ? Object.fromEntries(Object.entries(x).map(([k, v]) => [k, mac(v)])) : x;
const TEXT = EN ? en : ru;
export const { GUIDE, COMMON } = navigator.platform.startsWith('Mac') ? mac({ ...TEXT }) : TEXT;
/** Все шаги инструкции подряд: свои и общие. */
export const stepsOf = g => g.steps.flatMap(s => typeof s === 'string' ? COMMON[s](g) : [s]);
/** Снимки только самой Киры, у каждого языка свои. */
export const pic = src => 'help/' + (EN ? 'en/' : '') + src;

/** Какую инструкцию открыть: сюда попадают и по кнопке «Как подключить, по шагам». */
let want = null;
export const helpFor = id => { want = id; };

/** В тексте: **важное**, `что ввести или нажать`. */
const Rich = ({ t }) => t.split(/(\*\*[^*]+\*\*|`[^`]+`)/).map((p, i) => p.startsWith('**') ? html`<b key=${i}>${p.slice(2, -2)}</b>` : p.startsWith('`') ? html`<kbd key=${i}>${p.slice(1, -1)}</kbd>` : p);

function Shot({ src, alt, zoom }) {
  return html`<button class="shot" title="Увеличить" onClick=${() => zoom({ src, alt })}><img src=${pic(src)} alt=${alt} loading="lazy"/></button><span class="xs muted">${alt}</span>`;
}

function Entry({ g, open, toggle, go, zoom }) {
  const box = useRef(), [subs] = useOnce('subs', []), can = subs?.claude.tokens; // вход по токену есть не в каждой сборке
  useEffect(() => { if (open && want === g.id) { want = null; box.current?.scrollIntoView({ block: 'start' }); } }, [open]);
  const steps = stepsOf(g);
  return html`<section class="m x" ref=${box}><div class="top" role="button" tabindex="0" aria-expanded=${open} onClick=${toggle} onKeyDown=${e => { if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); toggle(); } }} style="cursor:pointer">
      <span class="ico"><${I} n=${g.icon ?? 'link'}/></span><div class="link"><b>${g.name}</b><span class="sm muted">${g.lead}</span></div><span class=${'badge ' + (g.free ? 'ok' : '')}>${g.price}</span></div>
    ${open && html`<div class="more guide"><p><${Rich} t=${g.about}/></p>${g.need && html`<p><${Rich} t=${g.need}/></p>`}
      ${g.site && html`<div class="row"><button class="btn on s" onClick=${() => call('site', { id: g.id }).catch(fail)}><${I} n="link"/>${g.site}</button><button class="btn s" onClick=${() => go('models')}>Открыть «Модели»</button></div>`}
      <ol>${steps.map((s, i) => html`<li key=${i}><p><${Rich} t=${s.t}/></p>${s.img && html`<${Shot} src=${s.img} alt=${s.alt} zoom=${zoom}/>`}</li>`)}</ol>
      ${g.pick && html`<h3>Какую модель выбрать</h3>${g.pick.map((t, i) => html`<p key=${i}><${Rich} t=${t}/></p>`)}`}
      <h3>Если не работает</h3><dl>${g.trouble.filter(([, a]) => can || !a.includes('setup-token')).map(([q, a]) => html`<div key=${q}><dt>${q}</dt><dd><${Rich} t=${a}/></dd></div>`)}</dl>
      ${g.data && html`<p class="sm muted"><${Rich} t=${g.data}/></p>`}${!g.own && html`<p class="xs muted">Проверено по сайту поставщика ${g.checked}. Кнопки на сайтах иногда переименовывают.</p>`}</div>`}</section>`;
}

export function Help({ go }) {
  const [open, setOpen] = useState(want ?? 'start'), [big, zoom] = useState(null);
  const no = useRef(); useEffect(() => { big && no.current?.focus(); }, [big]);
  const group = (t, d, kind) => html`<div class="col"><div><h2>${t}</h2><p class="sm muted">${d}</p></div><div class="list">${GUIDE.filter(g => g.kind === kind).map(g => html`<${Entry} key=${g.id} g=${g} go=${go} zoom=${zoom} open=${open === g.id} toggle=${() => setOpen(open === g.id ? null : g.id)}/>`)}</div></div>`;
  return html`<div class="wrap" style="max-width:760px;gap:30px">
    <div class="card col"><h2>Как подключить модель</h2><p>Модель — это то, чем Кира думает. Достаточно одной. Её можно держать на своём компьютере или взять через интернет.</p>
      <dl class="which"><div><dt>Не хочу, чтобы слова уходили в интернет</dt><dd>Модель на компьютере. Бесплатно, нужна видеокарта или терпение.</dd></div><div><dt>Хочу бесплатно и без скачивания</dt><dd>Groq или Google Gemini: нужен только ключ.</dd></div><div><dt>Уже плачу за ChatGPT или Claude</dt><dd>Модель по подписке: нажмите «Войти», ключ и другие программы не нужны.</dd></div><div><dt>Нужна самая умная для трудных задач</dt><dd>Claude, OpenAI или любая другая по ключу, за деньги.</dd></div></dl></div>
    ${group('Быстрый старт', 'Ничего устанавливать не нужно: только войти в свой аккаунт.', 'first')}
    ${group('Через интернет, по подписке', 'Если вы уже платите за ChatGPT или Claude, отдельный ключ не нужен.', 'plan')}
    ${group('На этом компьютере', 'Ничего не уходит в интернет, платить не за что.', 'home')}
    ${group('Через интернет, по ключу', 'Ключ — длинная строка, по которой поставщик вас узнаёт. Он хранится зашифрованным на этом компьютере.', 'key')}
    ${big && html`<div class="veil" role="dialog" aria-modal="true" aria-label=${big.alt} onClick=${() => zoom(null)} onKeyDown=${e => ['Escape', 'Enter', ' '].includes(e.key) && (e.preventDefault(), zoom(null))}><button class="big" ref=${no} title="Закрыть"><img src=${pic(big.src)} alt=${big.alt}/></button></div>`}</div>`;
}
