# Privacy

## What the guard contacts

| Who | When | What is sent |
|---|---|---|
| icanhazip.com, ipify.org or ident.me, or your own https address | only when a rule needs the country or external address, or when you press **Check network** | an empty request; the site sees your IP address, like any site |
| download.db-ip.com | once a month, can be turned off | nothing about you |

The country is found on your computer in the DB-IP Lite database. Your address is not sent to a geolocation service.

VPN, trusted network and DNS rules contact nobody.

## What is stored

In Kira's data folder: `guard.json` (settings), `guard-log.json` (log), `guard-use.json` (counters). Trusted networks contain the hardware address of the gateway. External addresses are kept in memory only.

The log never contains API keys, tokens, cookies, headers, passwords, request text, voice, documents, full URLs or external addresses. The log is kept for 7 days by default, up to 3000 entries. You can turn it off or clear it.

Exports leave out account names and local model names.

## Local only mode

No cloud AI, sign-in, token refresh, background check, update check or address check. Speech recognition and voice always run on your computer, in every mode. Two separate switches, off by default, allow servers on your local network and downloads you ask for. Pressing **Check network** yourself still contacts a check site.

Links that Kira opens go to your browser, and the guard does not control the browser.

## Telemetry

Kira has no telemetry, analytics or crash reporting.
