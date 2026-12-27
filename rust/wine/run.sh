#!/bin/bash
# Проверка установщика под Wine: rust/wine/run.sh ПАПКА_С_УСТАНОВЩИКОМ ПАПКА_ДЛЯ_СНИМКОВ
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); c=$HOME/.cache; mkdir -p "$2"
docker image inspect kira-wine:1 >/dev/null 2>&1 || docker build -t kira-wine:1 - < "$here/Dockerfile"
rm -f "$2"/stop "$2"/ready
docker run --rm --name kira-wine --network host --shm-size 1g --cpus 8 --memory 14g -v "$(realpath "$1")":/inst:ro -v "$(realpath "$2")":/out -v "$c/voice-assistant-models":/models:ro -v "$c/light":/light:ro -v "$c/kira-build/webview2":/wv:ro -v "$c/kira-build/wav":/wav:ro -v "$here":/t:ro -v "$here/../../tests/windows":/old:ro kira-wine:1 bash /t/inside.sh &
box=$!
node "$here/flow.mjs" "$2" || bad=1
touch "$2/stop"; wait $box; exit "${bad:-0}"
