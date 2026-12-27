import { html, useState, useEffect, useRef, I } from './lib.js';

/** Куда можно перевести. Адреса и коды — из кошелька автора программы; менять только вместе: код рисует тот же адрес. */
const EVM = '0x9e39F1aaBFf8Eb654eea6424959CE16e0495215D';
export const COINS = [
  { id: 'usdt-trc20', name: 'USDT', net: 'TRC20', chain: 'Tron (TRC20)', logo: 'usdt', qr: 'trc20', to: 'TWTWcsfBA832pvJd1onKD3xeA4f1Ff2DNK' },
  { id: 'usdt-erc20', name: 'USDT', net: 'ERC20', chain: 'Ethereum (ERC20)', logo: 'usdt', qr: 'evm', to: EVM },
  { id: 'usdc-erc20', name: 'USDC', net: 'ERC20', chain: 'Ethereum (ERC20)', logo: 'usdc', qr: 'evm', to: EVM },
  { id: 'usdt-bep20', name: 'USDT', net: 'BEP20', chain: 'BNB Chain (BEP20)', logo: 'usdt', qr: 'evm', to: EVM },
  { id: 'eth-erc20', name: 'Ethereum', net: 'ERC20', chain: 'Ethereum (ERC20)', logo: 'eth', qr: 'evm', to: EVM },
  { id: 'bnb-bep20', name: 'BNB', net: 'BEP20', chain: 'BNB Chain (BEP20)', logo: 'bnb', qr: 'evm', to: EVM },
  { id: 'btc', name: 'Bitcoin', net: '', chain: 'Bitcoin', logo: 'btc', qr: 'btc', to: 'bc1py6mx9fzz6ey92m0ywzrd5qxqrnkldg8gxfdn73hwcm4uwd8rsrzq8esgha' },
];

/** В окне программы буфер обмена бывает закрыт: тогда копируем по-старому, через выделение. */
async function copy(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* ниже второй способ */ }
  const t = document.createElement('textarea'); t.value = text; t.readOnly = true; t.style.cssText = 'position:fixed;opacity:0'; document.body.append(t); t.select();
  try { return document.execCommand('copy'); } catch { return false; } finally { t.remove(); }
}

export function Donate() {
  const [at, pick] = useState(COINS[0].id), [done, say] = useState(''), c = COINS.find(x => x.id === at), list = useRef();
  useEffect(() => { if (!done) return; const t = setTimeout(() => say(''), 2500); return () => clearTimeout(t); }, [done]);
  const choose = id => { pick(id); say(''); };
  // Стрелки ходят по списку, как в любом выборе одного из многих.
  const key = e => { const d = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (!d) return; e.preventDefault(); const i = (COINS.findIndex(x => x.id === at) + d + COINS.length) % COINS.length; choose(COINS[i].id); list.current?.children[i]?.focus(); };
  return html`<div class="wrap" style="max-width:760px">
    <div class="card col"><h2>Кира полностью бесплатная</h2><p>Мы будем благодарны любым вашим донатам: они помогут продолжать развивать сервис.</p></div>
    <div class="card donate"><div class="coins" role="radiogroup" aria-label="Валюта и сеть" ref=${list} onKeyDown=${key}>${COINS.map(x => html`<button key=${x.id} class="coin" role="radio" aria-checked=${x.id === at} tabindex=${x.id === at ? 0 : -1} onClick=${() => choose(x.id)}><img src=${`coins/${x.logo}.svg`} alt="" width="28" height="28"/><b>${x.name}</b><span class="muted">${x.net}</span></button>`)}</div>
      <div class="pay"><img class="qr" src=${`coins/qr-${c.qr}.png`} width="220" height="220" alt=${`QR-код адреса: ${c.name} ${c.net}`.trim()}/>
        <p class="sm">Переводите только в сети <b>${c.chain}</b>: перевод в другой сети потеряется.</p>
        <div class="path" data-raw>${c.to}</div>
        <button class="btn on" onClick=${async () => say(await copy(c.to) ? 'ok' : 'no')}><${I} n=${done === 'ok' ? 'check' : 'copy'}/>${done === 'ok' ? 'Скопировано' : done === 'no' ? 'Выделите адрес и скопируйте сами' : 'Скопировать адрес'}</button></div></div></div>`;
}
