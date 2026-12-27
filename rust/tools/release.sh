#!/bin/bash
# Выпуск новой версии: rust/tools/release.sh ПАПКА_С_ФАЙЛАМИ "Что нового"
# TARGET_SHA — коммит, из которого собраны файлы: на него встанет метка.
# В папке установщики и архивы для кнопки «Обновить» с понятными именами (Kira_1.7.0_macos_intel.dmg и т. п.).
# Подписывает архивы ключом с этого компьютера, собирает latest.json и создаёт выпуск. Программы у людей увидят его сами.
set -euo pipefail
dir=$(cd "$1" && pwd); notes=$2; repo=${KIRA_REPO:-MrTylerRott/kira}; key=${KIRA_KEY:-$HOME/.config/kira/update.key}
here=$(cd "$(dirname "$0")/.." && pwd); v=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)
for f in "$dir"/*.app.tar.gz "$dir"/*-setup.exe "$dir"/*.AppImage "$dir"/*.deb; do
  [ -e "$f" ] || continue; [ "$f.sig" -nt "$f" ] || docker run --rm -v "$dir":/r -v "$key":/k:ro -e TAURI_SIGNING_PRIVATE_KEY_PATH=/k -e TAURI_SIGNING_PRIVATE_KEY_PASSWORD= kira-build:1 cargo tauri signer sign "/r/$(basename "$f")" >/dev/null
done
python3 - "$dir" "$v" "$notes" "$repo" <<'P'
import sys, json, os, datetime
d, v, notes, repo = sys.argv[1:]
WHERE = {'darwin-aarch64': f'Kira_{v}_macos_apple-silicon.app.tar.gz', 'darwin-x86_64': f'Kira_{v}_macos_intel.app.tar.gz',
         'windows-x86_64': f'Kira_{v}_windows_x64-setup.exe', 'windows-i686': f'Kira_{v}_windows_x86-setup.exe', 'windows-aarch64': f'Kira_{v}_windows_arm64-setup.exe',
         'linux-x86_64': f'Kira_{v}_linux_x64.AppImage', 'linux-aarch64': f'Kira_{v}_linux_arm64.AppImage',
         # Установленному из .deb нужен .deb: программа сама знает, из чего её поставили, и сначала ищет такой ключ.
         'linux-x86_64-deb': f'Kira_{v}_linux_x64.deb', 'linux-aarch64-deb': f'Kira_{v}_linux_arm64.deb'}
out = {'version': v, 'notes': notes, 'pub_date': datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'), 'platforms': {}}
for k, f in WHERE.items():
    p = os.path.join(d, f)
    if not os.path.exists(p): sys.exit(f'нет файла {f}')
    out['platforms'][k] = {'signature': open(p + '.sig').read().strip(), 'url': f'https://github.com/{repo}/releases/download/v{v}/{f}'}
json.dump(out, open(os.path.join(d, 'latest.json'), 'w'), ensure_ascii=False, indent=2)
P
(cd "$dir" && rm -f SHA256SUMS.txt && sha256sum $(ls | grep -vE '\.sig$|latest.json') > SHA256SUMS.txt)
[ "${DRY:-}" ] && { ls -la "$dir"; exit; }
gh release create "v$v" --repo "$repo" --title "Kira $v" --target "${TARGET_SHA:-main}" --notes-file "${NOTES_FILE:-/dev/stdin}" $(ls "$dir"/* | grep -v '\.sig$') <<<"$notes"
# Закрытый репозиторий по открытому адресу отвечает 404: тогда смотрим через gh, а открытый адрес проверяем после открытия.
if [ "$(gh repo view "$repo" --json isPrivate --jq .isPrivate)" = true ]; then echo 'репозиторий закрыт: кнопка «Обновить» заработает после открытия' >&2; gh release download "v$v" -R "$repo" -p latest.json -O -
else curl -sfL --retry 5 --retry-all-errors "https://github.com/$repo/releases/latest/download/latest.json"; fi | python3 -c "import json,sys; v=json.load(sys.stdin)['version']; print('опубликована', v); sys.exit(v!='$v')"
