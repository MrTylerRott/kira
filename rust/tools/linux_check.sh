#!/bin/bash
# Живая проверка под Xvfb: rust/tools/linux_check.sh ПРОГРАММА ПАПКА_ДЛЯ_СНИМКОВ
# Своя шина D-Bus, свой диспетчер окон и своя связка ключей: как у человека на рабочем столе, но без него.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); app=$1; S=$2; mkdir -p "$S"
if [ -z "${KIRA_INSIDE:-}" ]; then
  export KIRA_INSIDE=1 ASSISTANT_HOME=${ASSISTANT_HOME:-$(mktemp -d)} XDG_SESSION_TYPE=x11; unset WAYLAND_DISPLAY
  exec xvfb-run -a -s "-screen 0 1440x900x24" dbus-run-session -- "$0" "$@"
fi
printf 'check' | gnome-keyring-daemon --unlock --components=secrets >/dev/null 2>&1
# Не Openbox: на Ubuntu 22.04 он после печати русского текста несколько секунд перечитывает раскладку и отстаёт от проверки.
xfwm4 >/dev/null 2>&1 & sleep 2
printf 'name = "Кира"\nformat = 2\n\n[model]\nlight = "off"\nhard = "think"\n\n[voice]\nvoice = "anna"\nlog_requests = true\n' > "$ASSISTANT_HOME/settings.toml"
# Модели речи уже скачаны — второй раз не качаем.
[ -d "${KIRA_SPEECH:-}" ] && ln -sfn "$KIRA_SPEECH" "$ASSISTANT_HOME/models"
python3 "$here/linux_window.py" >"$S/window.txt" 2>&1 & sleep 3
KIRA_CHECK_INPUT=1 timeout 900 "$app" --check 2>&1 | tee "$S/check.txt"
"$app" > "$S/out.txt" 2>&1 & K=$!
KIRA_CHECK_UI=1 timeout 400 "$app" --check "$S" 2>&1 | tee "$S/ui.txt"
[[ $(ps -o stat= -p $K) == [^Z]* ]] && echo 'ДА  программа работает до конца проверки' | tee -a "$S/ui.txt" || echo 'НЕТ программа закрылась сама' | tee -a "$S/ui.txt"
kill $K; sleep 2; cp "$ASSISTANT_HOME/log.txt" "$S/"; tail -40 "$S/log.txt"; bad=0
need() { grep -qE "$1" "$S/$2" || { echo "НЕ ПРОШЛО: $1 ($2)"; bad=1; }; }
need 'речь: Ok\("(Кира|Kira), открой калькулятор' check.txt; need '^английская речь: Ok\(".*planets' check.txt; need '^связка ключей: true, стирает: true' check.txt; need '^ДА  окно закрыто' check.txt; need '^ДА  отказ принят' ui.txt
grep -h '^НЕТ' "$S/check.txt" "$S/ui.txt" && bad=1; grep -q сбой "$S/log.txt" && { echo 'в журнале сбой'; bad=1; }; exit $bad
