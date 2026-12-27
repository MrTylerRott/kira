import { html, render, useState, useEffect, useRef, call, shell, listen, drag, useTheme, captionLook, I } from './lib.js';
/** Текст ответа поверх окон: для тех, кто не хочет или не может слушать. Мышь на нём — не исчезает, потянуть — переедет, место запомнит программа. */
function Caption() {
  const [c, set] = useState(null), box = useRef(), from = useRef(null);
  useTheme(c?.theme);
  useEffect(() => {
    let live = true; const go = () => call('caption').then(x => live && set(was => JSON.stringify(was) === JSON.stringify(x) ? was : x)).catch(() => {});
    go(); const off = listen('changed', go), t = window.__TAURI__ ? 0 : setInterval(go, 300);
    return () => { live = false; clearInterval(t); off.then(f => f()); };
  }, []);
  // Высоту знает только разложенный текст; окно подгоняется под него и лишь потом показывается.
  useEffect(() => { if (!c) return; const el = box.current; el.querySelector('p').scrollTop = 0; shell('caption_fit', { id: c.id, height: Math.ceil(el.querySelector('p').scrollHeight + 44) }); }, [c?.id]);
  if (!c) return null;
  // Цвета и прозрачность — из настроек; пусто — как у самого окна.
  const look = captionLook({ ink: c.ink, paper: c.paper, ia: c.ink_alpha, pa: c.paper_alpha });
  // Полоса прокрутки и крестик остаются собой; пальцем текст листают.
  const down = e => { const t = e.target; from.current = e.button || e.pointerType === 'touch' || t.closest('button') || (t.tagName === 'P' && e.offsetX >= t.clientWidth) ? null : [e.screenX, e.screenY, e.clientX, e.clientY, e.pointerType]; };
  const move = e => { const f = from.current; if (!f) return; if (!(e.buttons & 1)) from.current = null; else if (Math.hypot(e.screenX - f[0], e.screenY - f[1]) > 4) { from.current = null; drag(...f.slice(2)); } };
  return html`<div class=${look.class} style=${look.style} ref=${box} role="status" onPointerDown=${down} onPointerMove=${move} onMouseEnter=${() => call('caption_hold', { on: true })} onMouseLeave=${() => call('caption_hold', { on: false })}><img class="logo" src="logo.png" alt=""/><p tabindex="0" data-raw>${c.text}</p><button class="btn ic s" title="Закрыть" aria-label="Закрыть" onClick=${() => { set(null); call('caption_close'); }}><${I} n="x"/></button></div>`;
}
render(html`<${Caption}/>`, document.getElementById('app'));
