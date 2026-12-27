; Прежняя «Кира» на Python держит микрофон: просим её закрыться до установки. Её файлы не удаляем.
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-Process pythonw -ErrorAction SilentlyContinue | Where-Object { $$_.Path -like ($$env:LOCALAPPDATA + '\Assistant\*') } | Stop-Process -Force"`
  Pop $0
  ; Прежнюю версию убирает её же программа удаления, но молча: /S — без окна, /UPDATE — автозапуск, ярлыки и данные остаются.
  ReadRegStr $R9 SHCTX "${UNINSTKEY}" "UninstallString"
  ${If} $R9 != ""
    Call GetPreviousInstallLocation
    ${If} ${FileExists} "$PreviousInstallDir\uninstall.exe"
      !insertmacro CheckIfAppIsRunning "$PreviousInstallDir\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
      DetailPrint "Убираю прежнюю версию…"
      ClearErrors
      ExecWait '$R9 /S /UPDATE _?=$PreviousInstallDir' $0
      DetailPrint "Код удаления: $0"
      ; Запущенная на месте, сама себя она удалить не может. Не вышло — не беда: файлы заменятся новыми.
      Delete "$PreviousInstallDir\uninstall.exe"
      ; Выбрали другую папку — пустую прежнюю не оставляем. Непустую RMDir не тронет.
      ${If} $PreviousInstallDir != $INSTDIR
        RMDir "$PreviousInstallDir"
      ${EndIf}
      ClearErrors
      SetOutPath $INSTDIR
      DetailPrint "Устанавливаю новую версию…"
    ${EndIf}
  ${EndIf}
!macroend
!macro NSIS_HOOK_POSTINSTALL
  Delete "$DESKTOP\Голосовой помощник.lnk"
  Delete "$SMPROGRAMS\Голосовой помощник.lnk"
  ; Windows помнит прежний значок ярлыка: просим её перечитать значки.
  nsExec::Exec '"$SYSDIR\ie4uinit.exe" -show'
  Pop $0
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ; Шаблон Tauri после установки ждёт нажатия «Далее». Всё прошло успешно — сразу показываем последний экран.
  SetAutoClose true
!macroend
