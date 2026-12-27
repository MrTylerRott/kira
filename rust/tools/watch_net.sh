#!/bin/bash
# Независимое наблюдение: какие пакеты программа отправляет на самом деле (tcpdump на сетевой карте контейнера).
# rust/tools/watch_net.sh ПРОГРАММА_kira-dev ПАПКА_БИБЛИОТЕК
# Сервер разработчика работает один в отдельном контейнере. Сначала защита выключена: наблюдатель обязан увидеть пакеты.
# Поиск моделей по просьбе человека при остановке разрешён, поэтому в ней его не запускаем.
# Потом полностью локальный режим и аварийная остановка: не должно уйти ни одного пакета, даже вопроса к DNS.
set -euo pipefail
bin=$(realpath "$1"); so=$(realpath "$2"); src=$(cd "$(dirname "$0")/../.." && pwd)
docker run --rm -i --cpus 4 --cap-add NET_RAW --cap-add NET_ADMIN -v "$bin":/kira-dev:ro -v "$so":/so:ro -v "$src":/src:ro -e LD_LIBRARY_PATH=/so kira-build:1 bash -s <<'IN'
set -eu
(apt-get update -qq && apt-get install -y -qq tcpdump) >/dev/null 2>&1
export LD_LIBRARY_PATH=/so; mkdir -p /k; printf 'name = "Кира"\nformat = 3\n\n[model]\nlight = "off"\nhard = "off"\n' > /k/settings.toml
sleep 2; tcpdump -i eth0 -n -l -Q out 'not arp and not icmp6' >/net 2>/dev/null &
sleep 2; /kira-dev serve 5290 /k /src/rust/app/ui /bin/false demo >/log 2>&1 &
c() { curl -s -m 60 -d "{\"cmd\":\"$1\",\"args\":${2:-{\}}}" http://127.0.0.1:5290/call; echo; }
for i in $(seq 100); do curl -s -o /dev/null http://127.0.0.1:5290/ && break; sleep .2; done
far() { tail -n +"$1" /net; }
tries() {
  c provider_add '{"id":"own","url":"https://models.example.com/v1","key":"not-a-real-key"}'
  [ "$1" = stop ] || c search '{"text":"qwen"}' | cut -c1-120; c guard_geo; c command '{"text":"сколько планет в Солнечной системе?"}'; sleep 6
}
part() { echo "== $1"; from=$(($(wc -l < /net) + 1)); shift; "$@"; n=$(far "$from" | wc -l); echo "пакетов наружу: $n"; far "$from" | grep -oE '> [^ ]+' | sort | uniq -c | sort -rn | head -5; }
part "защита выключена" tries off; [ "$n" -gt 0 ] || { echo "НЕТ наблюдатель ничего не увидел: проверка не годится"; exit 1; }
c guard_local '{"on":true}' >/dev/null; sleep 2; part "полностью локальный режим" tries local; a=$n
c guard_local '{"on":false}' >/dev/null; c guard_stop_all '{"on":true}' >/dev/null; sleep 3; part "аварийная остановка" tries stop; b=$n
[ "$a" = 0 ] && [ "$b" = 0 ] && echo "ВСЁ ПРОШЛО" || { echo "ПРОВАЛ"; exit 1; }
IN
