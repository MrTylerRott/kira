import { call, shell, listen, drag, tr } from './lib.js';
import { live } from './orb.js';
const c = document.getElementById('orb');
let now = { mode: 'off' }, from = null, click = 0;
const o = live(c, s => { now = s; c.title = tr(s.status); });
// Спрятанный кружок не рисуется и ничего не спрашивает.
listen('orb_seen', on => o.run(on)); shell('orb_seen').then(on => o.run(on ?? true));
c.addEventListener('pointerdown', e => { if (e.button === 0) from = [e.screenX, e.screenY, e.clientX, e.clientY, e.pointerType]; });
c.addEventListener('pointermove', e => { if (from && e.buttons & 1 && Math.hypot(e.screenX - from[0], e.screenY - from[1]) > 4) { const f = from; from = null; drag(...f.slice(2)); } });
/** Щелчок: выключенную — включить, занятую — остановить, свободная слушает без имени. Двойной открывает окно. */
c.addEventListener('pointerup', e => {
  if (e.button !== 0 || !from) return; from = null;
  if (click) { clearTimeout(click); click = 0; shell('show_main'); return; }
  click = setTimeout(() => { click = 0; const m = now.mode;
    (m === 'off' ? call('mute', { on: false }) : m === 'think' || m === 'speak' || m === 'ask' ? call('halt') : call('listen')).catch(console.warn); }, 260);
});
addEventListener('contextmenu', e => { e.preventDefault(); shell('orb_menu'); });
