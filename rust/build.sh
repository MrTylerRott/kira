#!/bin/bash
# Любая команда cargo в контейнере сборки: ./build.sh cargo test
# Кэши лежат в ~/.cache/kira-build, не в проекте.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); cache=$HOME/.cache/kira-build; mkdir -p "$cache"/{registry,target,xwin,home,git}
tty=(); [ -t 0 ] && tty=(-it)
# Подпись обновлений: ключ лежит только на этом компьютере.
sign=(); k=$HOME/.config/kira/update.key; [ -f "$k" ] && sign=(-v "$k":/sign.key:ro -e TAURI_SIGNING_PRIVATE_KEY_PATH=/sign.key -e TAURI_SIGNING_PRIVATE_KEY_PASSWORD=)
exec docker run --rm "${tty[@]}" --cpus "${CPUS:-8}" --memory 14g -v "$(dirname "$here")":/src -v "$cache/registry":/usr/local/cargo/registry -v "$cache/git":/usr/local/cargo/git \
  -v "$cache/target":/target -v "$cache/xwin":/xwin -v "$cache/home":/home/dev -v "$HOME/.cache/voice-assistant-models":/speech:ro -v "$HOME/.cache/light":/light:ro \
  -e KIRA_SPEECH=/speech -e HOME=/home/dev -e CARGO_TARGET_DIR=/target -e XWIN_CACHE_DIR=/xwin -e XWIN_ACCEPT_LICENSE=1 -e CARGO_INCREMENTAL=0 -e CARGO_PROFILE_DEV_DEBUG=0 "${sign[@]}" ${RUN_ARGS:-} -w /src/rust kira-build:1 "$@"
