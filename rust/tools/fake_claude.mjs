#!/usr/bin/env node
// Подставной Claude Code для проверки программы без подписки: отвечает так же, как настоящий, поток строк JSON.
// auth status и auth login — как у настоящего; вход помнит файл рядом с временными.
import { createInterface } from 'node:readline'; import { existsSync, writeFileSync } from 'node:fs'; import { tmpdir } from 'node:os'; import { join } from 'node:path';
const mark = process.env.FAKE_CLAUDE_IN ?? join(tmpdir(), 'kira-fake-claude'), arg = process.argv.slice(2).join(' ');
if (arg.startsWith('auth status')) { const loggedIn = existsSync(mark); console.log(JSON.stringify({ loggedIn, ...loggedIn && { authMethod: 'claude.ai', subscriptionType: 'max' } })); process.exit(loggedIn ? 0 : 1); }
if (arg.startsWith('auth login')) { console.log("Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.ai/oauth/authorize?x=1"); await new Promise(r => setTimeout(r, 2500)); writeFileSync(mark, 'да'); process.exit(0); }
const key = process.env.CLAUDE_CODE_OAUTH_TOKEN; if (key && !key.includes('good')) { process.stdout.write(JSON.stringify({ type: 'result', is_error: true, api_error_status: 401, result: 'Failed to authenticate. API Error: 401 OAuth access token is invalid.' }) + '\n'); process.exit(1); }
const out = o => process.stdout.write(JSON.stringify(o) + '\n');
createInterface({ input: process.stdin }).once('line', l => {
  const text = JSON.parse(l).message.content.at(-1).text, say = t => out({ type: 'stream_event', event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: t } } });
  if (/просрочь токен/.test(text)) { out({ type: 'result', is_error: true, api_error_status: 401, result: 'Failed to authenticate. API Error: 401 OAuth access token is invalid.' }); process.exit(1); }
  const own = text.match(/<моё окно>\s*Открыт раздел «([^»]+)/); // как настоящая модель, отвечает по тексту окна
  const a = own ? `Открыт раздел «${own[1]}».` : /<текст>/.test(text) ? 'Good morning, world' : 'done "Во'; say(a); if (a.startsWith('done')) say('семь планет."');
  out({ type: 'result', is_error: false, result: a, usage: { input_tokens: 10, output_tokens: 9 } }); process.exit(0);
});
