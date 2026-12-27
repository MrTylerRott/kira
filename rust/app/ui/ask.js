import { html, render, call, usePoll, useTheme } from './lib.js';
/** Вопрос рядом с кружком: ответить можно и голосом, и кнопкой. */
function Ask() {
  const [s] = usePoll('state', 1000), q = s?.shown.ask;
  useTheme(s?.cfg.theme);
  const n = s?.notices.at(-1);
  if (!q && n) return html`<div class="ask" role="alertdialog" aria-label="Напоминание"><b>${n.text}</b><span>Скажите «отложи» или нажмите</span>
    <div><button class="btn" onClick=${() => call('notice', { id: n.id, snooze: 600 })}>Ещё 10 минут</button><button class="btn on" onClick=${() => call('notice', { id: n.id })}>Хорошо</button></div></div>`;
  if (!q) return null;
  return html`<div class="ask" role="alertdialog" aria-label="Подтвердите"><b>${q[0].toUpperCase() + q.slice(1)}?</b><span>Скажите «подтверждаю» или нажмите</span>
    <div><button class="btn" onClick=${() => call('reply', { yes: false })}>Нет</button><button class="btn on" onClick=${() => call('reply', { yes: true })}>Да</button></div></div>`;
}
render(html`<${Ask}/>`, document.getElementById('app'));
