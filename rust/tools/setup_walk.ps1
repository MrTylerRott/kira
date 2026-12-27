# Проходит установщик как человек и проверяет: после установки последний экран открывается сам. setup_walk.ps1 УСТАНОВЩИК ПАПКА_СНИМКОВ [ПРЕЖНИЙ_УСТАНОВЩИК]
# С прежним установщиком проверяет обновление: старая версия убирается сама, без второго окна и без вопросов.
param([string]$Setup, [string]$Out, [string]$Old = '')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static string Text(IntPtr h) { var s = new StringBuilder(200); GetWindowText(h, s, 200); return s.ToString().Replace("&", ""); }
}
'@
function Shot($n) { $b = [Windows.Forms.SystemInformation]::VirtualScreen; $i = New-Object Drawing.Bitmap $b.Width, $b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.X, $b.Y, 0, 0, $i.Size); $i.Save((Join-Path (Resolve-Path $Out) "$n.png")) }
$reg = 'HKCU:/Software/Microsoft/Windows/CurrentVersion'; $key = "$reg/Uninstall/Kira"; $name = '00-setup'
if ($Old) {
  $name = '00-update'
  # Начинаем с чистого места: прежняя версия поверх новой была бы понижением, а не обновлением.
  if (Test-Path $key) {
    $dir = (Get-ItemProperty $key).InstallLocation.Trim('"')
    Start-Process -Wait -FilePath (Join-Path $dir 'uninstall.exe') -ArgumentList '/S'
    for ($n = 0; $n -lt 120 -and ((Test-Path $key) -or (Test-Path (Join-Path $dir 'uninstall.exe'))); $n++) { Start-Sleep -Milliseconds 500 }   # удаляет её копия из временной папки
    if (Test-Path $key) { Write-Host 'НЕТ новая версия не удалилась перед проверкой обновления'; exit 1 }
  }
  Start-Process -Wait -FilePath $Old -ArgumentList '/S'
  $was = (Get-ItemProperty $key).DisplayVersion; $want = (Get-Item $Old).VersionInfo.ProductVersion; $new = (Get-Item $Setup).VersionInfo.ProductVersion
  if ($was -ne $want -or $was -eq $new) { Write-Host "НЕТ перед обновлением стоит $was, а нужна $want, новая $new"; exit 1 }
  Write-Host "ДА  перед обновлением стоит прежняя версия: $was"
  New-ItemProperty -Force -Path "$reg/Run" -Name 'Kira' -Value 'проверка' | Out-Null   # автозапуск обновление пережить обязано
}
$p = Start-Process -PassThru -FilePath $Setup
$other = @{}; $pages = 0
$ok = $false; $started = $false; $pressed = $false; $last = ''
try {
  for ($n = 0; $n -lt 360; $n++) {
    Start-Sleep -Milliseconds 500; $p.Refresh()
    if ($p.HasExited) { Write-Host "установщик закрылся, код $($p.ExitCode)"; break }
    # Любое чужое окно удаления — то самое, которое ждало «Закрыть».
    Get-Process | Where-Object { $_.Id -ne $p.Id -and $_.MainWindowHandle -ne 0 -and ($_.ProcessName -match '^(uninstall|Un[_.]|Au_)' -or $_.MainWindowTitle -match 'Удаление') } | ForEach-Object { if (-not $other[$_.Id]) { $other[$_.Id] = $_.MainWindowTitle; Write-Host "второе окно: $($_.ProcessName) «$($_.MainWindowTitle)»"; Shot "$name-second" } }
    if ($p.MainWindowHandle -eq 0) { continue }
    $b = [W]::GetDlgItem($p.MainWindowHandle, 1); $t = [W]::Text($b); $on = [W]::IsWindowEnabled($b)
    if ("$t $on" -ne $last) { $last = "$t $on"; Write-Host "кнопка «$t», доступна: $on" }
    if ($started) {
      if ($t -match 'Готово') { $ok = $true; Start-Sleep 1; Shot "$name-finish"; break }   # сюда попали без нажатия «Далее»
      continue
    }
    if (-not $on) { if ($pressed) { $started = $true }; continue }   # кнопка погасла после нажатия: идёт установка
    if ($t -match 'Установить|Далее') { $pages++; Shot "$name-page$pages"; [void][W]::PostMessage($b, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero); $pressed = $true; Start-Sleep -Milliseconds 300 }
  }
  if (-not $ok) { Shot "$name-stuck" }
} finally { if (-not $p.HasExited) { $p.Kill() } }
if ($ok) { Write-Host 'ДА  последний экран установщика открылся сам' } else { Write-Host 'НЕТ последний экран установщика не открылся сам'; exit 1 }
if ($Old) {
  $now = (Get-ItemProperty $key).DisplayVersion; $run = (Get-ItemProperty "$reg/Run").Kira
  foreach ($c in @(@(($other.Count -eq 0), 'второго окна при обновлении нет'), @(($now -eq (Get-Item $Setup).VersionInfo.ProductVersion), "после обновления: $now"), @(($run -eq 'проверка'), 'автозапуск сохранился'))) {
    if ($c[0]) { Write-Host "ДА  $($c[1])" } else { Write-Host "НЕТ $($c[1])"; $ok = $false }
  }
  Remove-ItemProperty "$reg/Run" -Name 'Kira'
  if (-not $ok) { exit 1 }
}
