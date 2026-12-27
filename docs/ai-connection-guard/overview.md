# AI Connection Guard: overview

AI Connection Guard controls when, where and how Kira connects to external services. It watches the network, blocks connections when the network breaks your rules, and lets a model on your computer answer instead.

Everything runs on your computer. There is no server, account or telemetry behind it.

## What it does

| Part | What it is responsible for |
|---|---|
| Network monitor | Reacts to system network events: address, interface, gateway, proxy, DNS and VPN changes |
| Verification | Asks a public site for your external address and finds the country locally, only when a rule needs it |
| Rules | Countries, VPN, trusted networks, addresses, DNS, per connection or shared |
| Gateway | Every request to an AI service, download and update passes through it, asks for permission and can be cut. The external address check goes out directly, see [Known limitations](known-limitations.md) |
| Emergency stop | Blocks all external AI connections until you release it, across restarts |
| Local fallback | Continues with a model on this computer without repeating finished steps |
| Activity log | What happened, why, and what was done. No addresses, keys or request text |
| Diagnostics | Simulates network changes through the same decision code, against a local test server |

## The order of decisions

1. Local only mode
2. Emergency stop, or a connection you stopped
3. Is this connection protected at all?
4. Is the network verified yet?
5. Does the network break a rule?
6. Is anything unknown? (Fail Closed blocks, Fail Open allows)
7. Is your approval required?

An earlier step always wins. An exception for one connection cannot override Local only mode or the emergency stop.

## Protection levels

| Level | Status |
|---|---|
| 1. Kira's own requests | Included |
| 2. Programs started by Kira (Claude Code) | Included |
| 3. System network filter | Not included, see [Known limitations](known-limitations.md) |

What has been tested where is listed in [Known limitations](known-limitations.md).

## Read next

[Getting started](getting-started.md) · [Protection modes](protection-modes.md) · [Advanced configuration](advanced-configuration.md) · [Provider integration](provider-integration.md) · [Network architecture](network-architecture.md) · [Privacy](privacy.md) · [Troubleshooting](troubleshooting.md) · [Known limitations](known-limitations.md) · [Developer guide](developer-guide.md)
