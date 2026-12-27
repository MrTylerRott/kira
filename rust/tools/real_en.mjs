// Настоящая модель на двух языках: node real_en.mjs АДРЕС — печатает вопросы, ответы и язык ответа. Сервер: kira-dev serve … real с light = "on".
const url = process.argv[2], nap = ms => new Promise(r => setTimeout(r, ms));
const call = async (cmd, args = {}) => { const v = await (await fetch(url + '/call', { method: 'POST', body: JSON.stringify({ cmd, args }) })).json(); if (v.error !== undefined) throw v.error; return v.ok; };
for (let i = 0; i < 240 && !(await call('state')).told; i++) await nap(1000);
console.log('модель:', (await call('state')).told); await call('set', { key: 'talk_lang', value: 'auto' }); let bad = 0;
const ask = async t => { const n = (await call('state')).shown.lines.length, at = Date.now(); await call('command', { text: t }); for (let i = 0; i < 3000; i++) { const s = await call('state'); if (!s.busy && s.shown.lines.length > n + 1) return [s.shown.lines.at(-1).text, (Date.now() - at) / 1000]; await nap(200); } return ['НЕТ ОТВЕТА', 600]; };
for (const [t, lang] of [['Hello, how are you today?', 'en'], ['How many planets are there in the solar system?', 'en'], ['Why is the sky blue?', 'en'], ['Tell me a short joke about cats.', 'en'], ['What can you do?', 'en'], ['Open the calculator and add 12 and 30', 'en'], ['Почему трава зелёная?', 'ru'], ['Поговори со мной по-английски', 'en'], ['Сколько ног у паука?', 'en'], ['What is the capital of France?', 'en'], ['Говори по-русски', 'ru'], ['Сколько планет в Солнечной системе?', 'ru']]) {
  const [a, s] = await ask(t), ru = (a.match(/[а-яё]/gi) ?? []).length, la = (a.match(/[a-z]/gi) ?? []).length, ok = lang === 'en' ? la > ru * 5 && la > 0 : ru > la; if (!ok) bad++; console.log(ok ? 'ДА ' : 'НЕТ', `[${s.toFixed(1)} с] ${t}\n      -> ${a}`);
}
console.log(bad ? 'НЕ НА ТОМ ЯЗЫКЕ: ' + bad : 'ВСЁ НА НУЖНОМ ЯЗЫКЕ'); process.exit(bad ? 1 : 0);
