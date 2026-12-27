#!/bin/bash
# Команда в контейнере Ubuntu 22.04, где собираются пакеты Linux: ./build-linux.sh cargo test
# Rust и загруженные библиотеки — те же, что у build.sh; папка сборки своя: glibc здесь старее.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); cache=$HOME/.cache/kira-build; mkdir -p "$cache"/{registry,target,home,git}
docker image inspect kira-linux:1 >/dev/null 2>&1 || docker build -q -t kira-linux:1 -f "$here/docker/Dockerfile.linux" "$here/docker"
tty=(); [ -t 0 ] && tty=(-it)
tools=/tool/usr/local/rustup/toolchains/$(docker run --rm kira-build:1 sh -c 'ls /usr/local/rustup/toolchains | head -1')/bin
exec docker run --rm "${tty[@]}" --cpus "${CPUS:-8}" --memory 14g --mount type=image,source=kira-build:1,destination=/tool -v "$(dirname "$here")":/src \
  -v "$cache/registry":/cargo/registry -v "$cache/git":/cargo/git -v "$cache/target":/target -v "$cache/home":/home/dev -v "$HOME/.cache/voice-assistant-models":/speech:ro \
  -e PATH="$tools:/tool/usr/local/cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" -e CARGO_HOME=/cargo -e HOME=/home/dev -e KIRA_SPEECH=/speech -e CARGO_TARGET_DIR=/target/platforms -e CARGO_INCREMENTAL=0 -e APPIMAGE_EXTRACT_AND_RUN=1 \
  ${RUN_ARGS:-} -w /src/rust kira-linux:1 "$@"
