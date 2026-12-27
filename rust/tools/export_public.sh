#!/bin/bash
# Чистая копия для открытого репозитория: rust/tools/export_public.sh ПУСТАЯ_ПАПКА
# Ничего не публикует. Берёт последний коммит без внутренних файлов (.gitattributes) и ищет секреты и личные следы.
set -euo pipefail
out=${1:?укажите пустую папку}; root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
mkdir -p "$out"; [ -z "$(ls -A "$out")" ] || { echo "папка не пуста: $out" >&2; exit 1; }
git -C "$root" archive HEAD | tar -x -C "$out"
r=0
gitleaks detect --no-git -s "$out" --no-banner --redact || r=1
# Пути разработчика и внутренние слова; почта и имена, если нужно, — через KIRA_TRACES='имя|почта'.
traces="/home/neuron|openclaw/workspace|[Вв]ладельца? (ПК|Mac|компьютера)${KIRA_TRACES:+|$KIRA_TRACES}"
if grep -rnIE "$traces" "$out" --exclude=export_public.sh | cut -c1-200; then echo "найдены личные следы" >&2; r=1; fi
echo "файлов: $(find "$out" -type f | wc -l), папка: $out"; exit $r
