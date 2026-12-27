# Publication

The public repository is a clean copy. The working history contains private correspondence about the project and is not published.

## How a version is published

```bash
rust/tools/export_public.sh ~/kira-public   # clean copy + checks
rust/tools/release.sh FOLDER "What is new"  # installers, checksums, latest.json
```

`export_public.sh` takes the last commit without the files marked `export-ignore` in `.gitattributes`, scans the copy for secrets with gitleaks and looks for personal traces. It publishes nothing and stops with an error if anything is found.

## Checked

| Item | Result |
|---|---|
| Secrets in the files (gitleaks) | none found |
| Personal settings, databases, logs, recordings | none in the repository |
| Private servers and personal endpoints | none. Tests use `127.0.0.1`, private ranges and a few well-known public DNS addresses |
| Default settings | no country, provider or account is preselected |
| Keys and client secrets inside the program | none |

## If you fork

1. Choose your own name, icon and `identifier` ([COPYRIGHT.md](../../COPYRIGHT.md)).
2. In `rust/app/tauri.conf.json` set your own update address and `pubkey`; in `rust/crates/core/src/report.rs` your own repository.
3. Replace the donation addresses in `rust/app/ui/donate.js` and `README.md`.
4. Read [auth.md](auth.md) about signing in to ChatGPT and Claude.

## Known limits

- Installers are not signed by Microsoft or Apple, so both systems warn at the first start.
- Source comments and the Windows installer are in Russian.
