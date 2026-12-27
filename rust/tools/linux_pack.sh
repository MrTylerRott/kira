#!/bin/bash
# Пакеты Linux: rust/tools/linux_pack.sh. Собирать на Ubuntu 22.04: с более новой glibc программа там не запустится.
# Нужны patchelf и tauri-cli. Готовое — в $OUT (по умолчанию target/linux): Kira_<версия>_linux_<x64|arm64>.deb и .AppImage.
set -euo pipefail
cd "$(dirname "$0")/.."; T=${CARGO_TARGET_DIR:-$PWD/target}; OUT=${OUT:-$T/linux}; v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $(uname -m) in x86_64) arch=x64;; aarch64) arch=arm64;; *) echo "процессор $(uname -m) не поддержан"; exit 2;; esac
tauri=$(command -v tauri || true); [ -n "$tauri" ] || tauri="cargo tauri"
cargo build --release -p kira-core
D=$(find "$T" -path '*sherpa-onnx-prebuilt*' -name libsherpa-onnx-c-api.so | head -1); mkdir -p app/dll; cp "$(dirname "$D")"/lib{sherpa-onnx-c-api,onnxruntime}.so app/dll/
cd app; no='{"bundle":{"createUpdaterArtifacts":false}}'
$tauri build ${FEATURES:+--features "$FEATURES"} --no-bundle --config "$no"
# Сборка вписывает в программу путь к папке этого компьютера: у людей ему делать нечего.
patchelf --set-rpath '$ORIGIN:$ORIGIN/../lib/Kira' "$T/release/Kira"
rm -rf "$T/release/bundle"; LD_LIBRARY_PATH=$PWD/dll $tauri bundle --bundles deb,appimage --config "$no"
mkdir -p "$OUT"; rm -f "$OUT"/Kira_*; cp "$T"/release/bundle/deb/*.deb "$OUT/Kira_${v}_linux_$arch.deb"; cp "$T"/release/bundle/appimage/*.AppImage "$OUT/Kira_${v}_linux_$arch.AppImage"; ls -la "$OUT"
