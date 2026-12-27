# Sign-in audit

Checked on 2026-12-27 against the official pages linked below. Every user connects their own accounts; the program contains no keys, no client secrets and no borrowed client identifiers.

| Method | In Kira | Public build | Why |
|---|---|---|---|
| OpenAI API key | yes | ready | The user's own key, kept in the system's protected storage |
| Sign in with ChatGPT (plan usage) | yes | ready for an open-source, locally run app | [Documented by OpenAI](https://developers.openai.com/siwc/token-sharing-open-source.md) for open-source and locally hosted apps. Paid or remotely hosted apps must apply to OpenAI first |
| Codex CLI | no, since 1.5.0 | not needed | Replaced by the official sign-in |
| Anthropic API key | yes | ready | The way [recommended by Anthropic](https://code.claude.com/docs/en/legal-and-compliance.md) for developers |
| Claude Code CLI, unmodified, user signs in themselves | yes | possible under conditions, see below | |
| Claude Agent SDK | no | — | Would require an API key |
| Own OAuth sign-in to Claude | no | must not be added | Third-party apps may not offer Claude.ai login |
| Storing a `claude setup-token` token | only with the build feature `claude-token` | **left out** | Developers may not collect or store session tokens |
| Gemini, Groq, DeepSeek, OpenRouter, Mistral, xAI, Z.ai | API key | ready | The user's own key |

## Sign in with ChatGPT

Kira registers itself dynamically: OpenAI issues a separate client identifier to each user at the first sign-in. Sign-in opens in the system browser with PKCE, and the answer returns to `127.0.0.1`. The user may refuse plan usage. Tokens are kept in the system's protected storage and are revoked at sign-out.

## Claude

Anthropic separates two cases on [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance.md):

1. **Not permitted**: offering Claude.ai login in one's own application, routing requests through users' plan credentials, collecting or storing their tokens. Kira's token field fell under this. It is compiled only with the feature `claude-token`, which is off by default. A public build neither reads nor deletes a token stored by a private build, so switching back loses nothing.
2. **Permitted**: an end user signs in to the unmodified Claude Code program with their own subscription. A product that preinstalls or runs Claude Code must accept Anthropic's Commercial Terms, leave the program and its sign-in methods unchanged, and leave billing between the user and Anthropic.

Kira downloads the program from Anthropic after the user presses the button, checks its signature, does not modify it, and leaves sign-in to Anthropic's own page.

**Open question:** the page does not say whether the Commercial Terms apply to a free open-source program that downloads Claude Code at the user's request. Kira's publisher has not accepted them and has no answer from Anthropic yet. If Anthropic objects, this sign-in will be removed. The API key does not depend on the answer.

The names Claude, ChatGPT and others may appear only as plain text that says what Kira works with.

## Building

| Build | Command |
|---|---|
| Public | `cargo tauri build` |
| Private, with the Claude token field | `cargo tauri build --features claude-token` |

In GitHub Actions the same choice is the repository variable `KIRA_FEATURES`; when it is absent, the public variant is built.
