export LANG=C.UTF-8 LC_ALL=C.UTF-8 WINEDEBUG=-all WINEARCH=win64 WINEPREFIX=/tmp/wp HOME=/tmp XDG_RUNTIME_DIR=/tmp/xdg DISPLAY=:9; mkdir -p /tmp/xdg; chmod 700 /tmp/xdg
Xvfb :9 -screen 0 1400x1000x24 >/dev/null 2>&1 &
pulseaudio --start --exit-idle-time=-1 -n -L "module-null-sink sink_name=out" -L "module-null-sink sink_name=mic" -L "module-remap-source master=mic.monitor source_name=TestMic" -L module-native-protocol-unix >/dev/null 2>&1
sleep 1; wineboot -i >/dev/null 2>&1; wineserver -w; wine reg add 'HKLM\Software\Microsoft\Windows NT\CurrentVersion\AeDebug' /v Auto /d 0 /f >/dev/null 2>&1
U=/tmp/wp/drive_c/users/root; A=$U/AppData/Local/Assistant; mkdir -p $A/models
S() { import -window root /out/$1.png; }; C() { xdotool mousemove $1 $2 click 1; sleep ${3:-1}; }
W() { for i in $(seq $2); do sleep 1; grep -qa "$1" $A/log.txt 2>/dev/null && return; done; echo "НЕ ДОЖДАЛСЯ: $1"; }
P() { echo "процессов: Kira $(ps ax -o args | grep -ic '[K]ira.exe'), движок $(ps ax -o args | grep -ic '[l]lama-server.exe.* -m')"; }
echo "== WebView2"; timeout 400 wine /wv/setup.exe /silent /install >/dev/null 2>&1; wine taskkill /f /im MicrosoftEdgeUpdate.exe >/dev/null 2>&1; sleep 2; find "/tmp/wp/drive_c/Program Files (x86)/Microsoft/EdgeWebView/Application" -maxdepth 1 2>/dev/null | tail -3
for m in sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en-2026-11-28 sherpa-onnx-supertonic-3-tts-int8-2026-05-11 silero_vad.onnx kira-voice-1; do ln -s /models/$m $A/models/$m; done
# Защищённые соединения в Wine не работают, поэтому движок кладём готовым — туда, куда его скачала бы программа.
ln -s "/light/win/./x" $A/llama-b13665
# Встроенная в Wine msvcp140 держит запросы к llama-server около двух минут, поэтому ему нужна настоящая.
cp /light/msvc/dll/* /tmp/wp/drive_c/windows/system32/; for d in msvcp140 vcruntime140 vcruntime140_1; do wine reg add 'HKCU\Software\Wine\AppDefaults\llama-server.exe\DllOverrides' /v $d /d native /f >/dev/null 2>&1; done
# Настройки от 0.4.0: прежний файл должен подойти.
mkdir -p "$U/Desktop"; printf 'name = "Кира"\n\n[model]\nlight = "on"\nhard = "think"\n\n[voice]\nlog_requests = true\n' > $A/settings.toml
mkdir -p $U/AppData/Local/Strata /tmp/strata/Models/VoiceHelper; ln -s /light/Qwen3.5-4B-Q4_K_M.gguf /light/Qwen3.5-2B-Q4_K_M.gguf /tmp/strata/Models/VoiceHelper/; printf '{"data_dir": "Z:\\\\tmp\\\\strata\\\\Models"}' > $U/AppData/Local/Strata/app-settings.json
echo "== установка"; timeout 300 wine /inst/*setup.exe /S >/dev/null 2>&1; echo "код $?"; I=$(find $U/AppData/Local -name Kira.exe | head -1); echo "$I"; ls -la "$(dirname "$I")" | awk '{print $5,$9}'; ls "$U/Desktop"
export WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--no-sandbox --use-angle=swiftshader --enable-unsafe-swiftshader --remote-debugging-port=9333"
echo "== проверка частей"; wine /wv/../inst/none >/dev/null 2>&1; (timeout 60 wine notepad 'Z:\t\inside.sh' >/dev/null 2>&1 &); sleep 4; (cd "$(dirname "$I")" && KIRA_CHECK_INPUT=1 timeout 200 wine "$I" --check); cat $A/check.txt; echo; wine taskkill /f /im notepad.exe >/dev/null 2>&1
echo "== запуск"; (cd "$(dirname "$I")" && wine "$I" >/tmp/k.txt 2>&1 &); W 'Готов. Команды' 400; sleep 6; S 1-kira; P
touch /out/ready; for i in $(seq 1500); do [ -f /out/stop ] && break; sleep 1; done # остальное проверяет flow.mjs
echo "== второй запуск"; (cd "$(dirname "$I")" && timeout 20 wine "$I" >/dev/null 2>&1); P
echo "== аварийное закрытие"; wine taskkill /f /im Kira.exe >/dev/null 2>&1; sleep 4; P
echo "### журнал"; tail -60 $A/log.txt; echo "### вывод"; tail -5 /tmp/k.txt; echo "### файлы"; ls $A; echo END
