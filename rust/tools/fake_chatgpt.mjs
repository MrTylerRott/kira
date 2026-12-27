#!/usr/bin/env node
// Подставной ChatGPT для проверки программы без подписки: вход в браузере, пропуска и ответы по описанию developers.openai.com/siwc.
// node fake_chatgpt.mjs ПОРТ, программе — KIRA_CHATGPT=http://127.0.0.1:ПОРТ. Страница входа сразу «соглашается» и возвращает в Киру.
import { createServer } from 'node:http'; import { createHash, createSign, generateKeyPairSync, randomBytes } from 'node:crypto';
const port = +process.argv[2] || 5297, me = `http://127.0.0.1:${port}`, { publicKey, privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 }), codes = new Map(), b64 = x => Buffer.from(typeof x === 'string' ? x : JSON.stringify(x)).toString('base64url');
let access = '', refresh = '', n = 0;
const passport = (client, nonce) => { const t = `${b64({ alg: 'RS256', kid: 'k' })}.${b64({ iss: me, aud: client, sub: 'user-1', email: 'anna@example.com', nonce, exp: Math.floor(Date.now() / 1000) + 3600 })}`; return `${t}.${createSign('RSA-SHA256').update(t).sign(privateKey).toString('base64url')}`; };
const model = (slug, display_name, efforts, fast) => ({ slug, display_name, visibility: 'list', supported_reasoning_levels: efforts.map(effort => ({ effort })), service_tiers: fast ? [{ id: 'priority', name: 'Fast' }] : [], support_verbosity: true, default_verbosity: 'low' });
// Длинный ответ списком и с кавычками внутри: его надо прочитать вслух целиком, 9 фраз.
const LONG = 'done "Небо голубое из-за рассеяния света. Вот как это работает:\n1. Солнечный свет состоит из всех цветов радуги, просто мы видим их вместе как белый\n2. Синие волны рассеиваются в воздухе намного сильнее красных\n3. Поэтому синий свет приходит к нам со всех сторон\nНа закате путь света длиннее, и синий успевает рассеяться почти весь. Это явление называют "рассеянием Рэлея". На Луне воздуха нет, поэтому небо там всегда чёрное. Вот и весь секрет голубого неба."';
createServer(async (q, r) => {
  let body = ''; for await (const c of q) body += c; const u = new URL(q.url, me), say = (code, v) => { r.writeHead(code, { 'content-type': 'application/json' }); r.end(JSON.stringify(v)); }, f = new URLSearchParams(body);
  const tokens = () => { access = 'at-' + randomBytes(6).toString('hex'); refresh = 'rt-' + ++n; return { access_token: access, refresh_token: refresh, token_type: 'Bearer', expires_in: 3600 }; };
  if (u.pathname === '/api/accounts/authorize') {
    const p = u.searchParams, code = 'c' + ++n; if (!p.get('ext_agent_host_id') || !p.get('scope').includes('chatgpt.tokens.use.direct')) return say(400, { error: 'invalid_request' }); codes.set(code, p); const to = new URL(p.get('redirect_uri')); to.searchParams.set('code', code); to.searchParams.set('state', p.get('state')); if (p.get('client_id') === 'dynamic_agent_client') to.searchParams.set('client_id', 'oaiapp_' + n);
    return setTimeout(() => { r.writeHead(302, { location: to.href }); r.end(); }, 1500);
  }
  if (u.pathname === '/.well-known/jwks.json') return say(200, { keys: [{ ...publicKey.export({ format: 'jwk' }), kid: 'k', alg: 'RS256', use: 'sig' }] });
  if (u.pathname === '/api/accounts/oauth/token') {
    if (f.get('grant_type') === 'refresh_token') return f.get('refresh_token') === refresh ? say(200, tokens()) : say(400, { error: 'invalid_grant' });
    const p = codes.get(f.get('code')); codes.delete(f.get('code')); if (!p || createHash('sha256').update(f.get('code_verifier')).digest('base64url') !== p.get('code_challenge') || f.get('redirect_uri') !== p.get('redirect_uri')) return say(400, { error: 'invalid_grant' });
    return say(200, { ...tokens(), id_token: passport(f.get('client_id'), p.get('nonce')), scope: p.get('scope') });
  }
  if (u.pathname === '/api/accounts/oauth/revoke') return say(200, {});
  if (q.headers.authorization !== 'Bearer ' + access) return say(401, { detail: 'no' });
  if (u.pathname === '/v1/models') return say(200, { models: [model('gpt-6.3-astra', 'GPT-6.3-Astra', ['low', 'medium', 'high'], true), model('gpt-6.2-sol', 'GPT-6.2-Sol', ['low', 'medium', 'high'], true), model('gpt-6-luna', 'GPT-6-Luna', ['low', 'medium'], false)] });
  if (u.pathname !== '/v1/responses') return say(404, { error: 'нет такого' });
  const v = JSON.parse(body), text = v.input[0].content.at(-1).text.split('Просьба: ').at(-1); if (v.store !== false || v.stream !== true) return say(400, { error: { code: 'subscription_sharing_unsupported_capability', message: 'store' } });
  const a = /с каким усилием/i.test(text) ? `done "${v.model} ${v.reasoning?.effort} ${v.service_tier ?? 'обычно'}"` : /Answer in English|по-английски/i.test(text) ? 'done "There are eight planets in the solar system."' : /почему небо голубое/i.test(text) ? LONG : 'done "В Солнечной системе восемь планет."';
  r.writeHead(200, { 'content-type': 'text/event-stream' }); const ev = x => r.write(`event: ${x.type}\ndata: ${JSON.stringify(x)}\n\n`);
  ev({ type: 'response.created' }); ev({ type: 'response.output_item.added', item: { type: 'message', id: 'a' } }); for (const delta of a.match(/.{1,9}/gsu)) ev({ type: 'response.output_text.delta', item_id: 'a', delta });
  ev({ type: 'response.completed', response: { output: [], usage: { input_tokens: 900, input_tokens_details: { cached_tokens: 700 }, output_tokens: 14 } } }); r.end();
}).listen(port, '127.0.0.1', () => console.log('подставной ChatGPT: ' + me));
