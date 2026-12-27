# Provider integration

The rule engine knows no provider names. Kira describes each connection in a registry, and the rules work with that description.

| Field | Meaning |
|---|---|
| `id` | Stable identifier: `openai`, `openai.2` for a second account |
| `group`, `group_name`, `name` | Provider and the name shown to the user |
| `host` | Main server |
| `kind` | `Ai`, or `Service { by_request }` for updates and downloads |
| `auth` | `Plan`, `Key` or `Open` |
| `place` | `Device`, `Lan` or `Internet`, decided by address, not by name |
| `custom` | The user typed the address, so it may point into a local network |
| `process` | Requests are made by a separate program started by Kira |
| `control` | `Full`, or `Partial` when another program does the networking |

A connection missing from the registry is treated as an external AI service, so a mistake blocks access instead of opening it.

## Adding a provider that speaks the OpenAI protocol

1. Add one row to `ALL` in `crates/core/src/cloud.rs`.
2. Add its display name to `GROUPS` in `crates/core/src/guard/links.rs`.

Requests, model lists, key checks, per-account rules, log and statistics work from there. The guard crate does not change.

## Adding a provider with its own client

1. Build the HTTP client with `llm::cloudy(id, url, timeout)`; it goes through the gateway.
2. Call `guard::permit(id)` before preparing a request. It explains a refusal; the gateway enforces it.
3. Wrap errors with `guard::broke(id, "…")` so the user sees the reason instead of a network error.
4. Report the connection in `App::sync_links`.

For an external program, call `guard::dress(&mut command, id)`. It sets the proxy variables and removes `NO_PROXY`.

`tests/guard_wire.rs` runs every connection against a blocked gateway and fails if anything reaches the network.

## Ollama and local servers

An address on `127.0.0.1` does not prove that the model runs locally. Kira checks the model: Ollama cloud models are treated as an external connection with **partial** control, because Ollama makes the outgoing connection itself.
