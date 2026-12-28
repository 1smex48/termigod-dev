#Requires -Version 7.0
# Abre `termigod` en una ventana de verdad, con ajustes y carpetas propios, y ejecuta un
# guion de pasos con teclado y ratón inyectados. Solo en Windows, con la distribución de
# teclado Español (España). Ejemplo, desde la raíz del repositorio:
#
#   pwsh docs/decisions/0014-datos/guion.ps1 -Steps terminales
#
# Deja las capturas y `perf.log` en `target/ventana/<nombre>/`, que borra al empezar.
#
# Solo empieza si nadie ha tocado la máquina en `MinIdle` segundos, porque le quita el foco
# a lo que haya delante, y se para si la ventana deja de estarlo. Los terminales son
# PowerShell 7 sin perfil, con el historial en esa misma carpeta: no toca nada del usuario,
# salvo el portapapeles en los pasos que lo dicen.
param(
    # Un nombre de `pasos/`, sin `.ps1`, o la ruta de otro guion.
    [Parameter(Mandatory)][string]$Steps,
    # El ejecutable: por defecto, el de `cargo build -p tg-app --release`.
    [string]$Exe = '',
    [int]$MinIdle = 300
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot/../../..").Path
$tools = "$repo/spikes/s1-gpui-kit/tools"
if (-not $Exe) { $Exe = "$repo/target/release/termigod.exe" }
if (-not (Test-Path $Exe)) { throw 'no está el ejecutable: cargo build -p tg-app --release' }
if (-not (Test-Path $Steps)) { $Steps = "$PSScriptRoot/pasos/$Steps.ps1" }
$Steps = (Resolve-Path $Steps).Path
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Ocio {
  [StructLayout(LayoutKind.Sequential)] struct L { public uint size, time; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref L l);
  public static double Seconds() { var l = new L(); l.size = 8; GetLastInputInfo(ref l); return unchecked((uint)Environment.TickCount - l.time) / 1000.0; }
}
'@
$all = "$repo/target/ventana"
New-Item -ItemType Directory -Force $all | Out-Null
$idle = [Ocio]::Seconds()
# Lo inyectado también cuenta como uso: vale si desde el guion anterior no ha habido nada más.
$last = "$all/ultimo.txt"
$mine = (Test-Path $last) -and $idle -ge ((Get-Date) - [datetime](Get-Content $last)).TotalSeconds - 1.5
if ($idle -lt $MinIdle -and -not $mine) {
    'la máquina se está usando (quieta desde hace {0:n0} s): no se abre nada' -f $idle
    exit 3
}
$dir = "$all/$([IO.Path]::GetFileNameWithoutExtension($Steps))"
if (Test-Path $dir) { Remove-Item -Recurse -Force -Confirm:$false $dir }
New-Item -ItemType Directory -Force $dir | Out-Null
$dir = (Resolve-Path $dir).Path -replace '\\', '/'
$settings = "$dir/settings.toml"
$log = "$dir/perf.log"

# Escribe los ajustes de la app. `$more` va detrás de `[shell]`.
function Set-Settings([string]$more = '', [string]$program = 'pwsh') {
    @"
[shell]
program = '$program'
args = ['-NoLogo', '-NoProfile', '-NoExit', '-Command', "Set-PSReadLineOption -HistorySavePath '$dir/historial.txt' -PredictionSource None; Set-Location '$dir'"]
$more
"@ | Set-Content -Encoding utf8NoBOM $settings
}
# Escribe uno de los archivos que guarda la app de las disposiciones.
function Set-Layout([string]$name, [string]$text) {
    New-Item -ItemType Directory -Force "$dir/datos/layouts" | Out-Null
    $text | Set-Content -Encoding utf8NoBOM "$dir/datos/layouts/$name.json"
}
# La disposición con la que se tomaron las coordenadas de algunos pasos, que era la de fábrica
# hasta el 2026-12-27: los agentes, el terminal y, a la derecha, la zona vacía del editor.
function Set-OldLayout {
    Set-Layout 'terminal-first' (@(
        '{"version":2,"root":{"split":{"axis":"horizontal","children":['
        '{"weight":18,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},'
        '{"weight":52,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}},'
        '{"weight":30,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}]}}}'
    ) -join '')
}
function Front { & "$tools/ventana.ps1" -ProcessId $app.Id -Action front | Out-Null }
function Resize-App([string]$action) { & "$tools/ventana.ps1" -ProcessId $app.Id -Action $action | Out-Null; Wait 700 }
function Keys([string]$keys, [int]$delay = 40) { & "$PSScriptRoot/teclas.ps1" -ProcessId $app.Id -Keys $keys -DelayMs $delay | Out-Null }
function Text([string]$text, [int]$delay = 12) { & "$PSScriptRoot/teclas.ps1" -ProcessId $app.Id -Text $text -DelayMs $delay | Out-Null }
function Mouse([string]$do) { & "$PSScriptRoot/raton.ps1" -ProcessId $app.Id -Do $do }
function Wait([int]$ms) { Start-Sleep -Milliseconds $ms }
function Wait-Window($process) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (-not $process.HasExited -and $process.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($watch.Elapsed.TotalSeconds -gt 15) { throw 'no aparece la ventana en 15 s' }
        Wait 20; $process.Refresh()
    }
}
# Le quita el foco a la app: pone delante una ventana pequeña de este guion.
$script:other = $null
function Blur {
    if (-not $script:other) {
        # Se enseña dos veces porque en un proceso oculto la primera no cuenta.
        $form = 'Add-Type -AssemblyName System.Windows.Forms; $f = [System.Windows.Forms.Form]::new(); $f.Text = ''guion''; $f.Width = 240; $f.Height = 90; $f.Show(); $f.Hide(); $f.Show(); [System.Windows.Forms.Application]::Run($f)'
        $script:other = Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', $form
        Wait-Window $script:other
    }
    & "$tools/ventana.ps1" -ProcessId $script:other.Id -Action front | Out-Null
}
# Lo que ha escrito en un archivo un comando tecleado en el terminal.
function Wrote([string]$name) { Wait 400; if (Test-Path "$dir/$name") { (Get-Content -Raw "$dir/$name").TrimEnd() } }
# Los programas que ha abierto la app, sin contar los de ConPTY.
function Kids { @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)" | Where-Object Name -ne 'OpenConsole.exe') }
# Los fotogramas pintados hasta ahora. Sin ninguno, o sin la cabecera, el registro no es el
# que se espera, y una cuenta de cero no querría decir nada.
function Renders {
    $lines = @(Get-Content $log)
    $renders = @($lines -match '^render ').Count
    if (-not ($lines -match '^app ') -or -not $renders) { throw 'el registro no lleva `app` o ningún `render`' }
    $renders
}
# En una tabla, y no en una variable suelta, porque `raton.ps1` también hace capturas.
$count = @{ shots = 0; bad = 0 }
function Shot([string]$what) {
    $count.shots++
    $file = '{0:d2}-{1}.png' -f $count.shots, $what
    & "$tools/shot.ps1" -ProcessId $app.Id -Out "$dir/$file" | Out-Null
    '{0}: {1} programas' -f $file, @(Kids).Count
}
# Una comprobación que se puede hacer sin mirar una captura.
function Check([string]$what, [bool]$ok, $seen = '') {
    if (-not $ok) { $count.bad++ }
    '{0}: {1}{2}' -f $(if ($ok) { 'bien' } else { 'MAL' }), $what, $(if ("$seen") { " ($seen)" })
}
# Ejecuta algo que usa el portapapeles y deja al acabar lo que tuviera el usuario: su texto,
# su HTML y su RTF. No los enseña ni los guarda en el disco; otros formatos se pierden.
function Use-Clipboard([scriptblock]$do) {
    Add-Type -AssemblyName System.Windows.Forms
    $kept = [System.Windows.Forms.DataObject]::new()
    $had = [System.Windows.Forms.Clipboard]::GetDataObject()
    foreach ($format in 'UnicodeText', 'HTML Format', 'Rich Text Format') {
        if ($had -and $had.GetDataPresent($format)) { $kept.SetData($format, $had.GetData($format)) }
    }
    try { & $do } finally {
        if ($kept.GetFormats().Count) { [System.Windows.Forms.Clipboard]::SetDataObject($kept, $true) }
        else { [System.Windows.Forms.Clipboard]::Clear() }
    }
}

# Un guion puede preparar los ajustes y los datos antes de abrir: lo que va en `$prepare`.
$prepare = $null
Set-Settings
# La pantalla principal ya está elegida, o la app se abriría con el selector. Unos pasos que lo
# quieran ver borran este archivo en su `$prepare`.
Set-Layout 'main-surface' '"terminal-first"'
. $Steps
if ($prepare) { & $prepare }
$app = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput "$dir/out.txt" -RedirectStandardError "$dir/err.txt" `
    -ArgumentList '--perf-log', "`"$log`"", '--settings', "`"$settings`"", '--data', "`"$dir/datos`""
[void]$app.Handle
$done = $false
try {
    Wait-Window $app
    Front; Wait 1500
    & $test
    $done = $true
} catch { "PARADO: $_" } finally {
    if ($script:other) { $script:other.Kill() }
    if (-not $app.HasExited) {
        $kids = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)")
        $closing = [Diagnostics.Stopwatch]::StartNew()
        # Lo mismo que la X. Con la compilación de desarrollo hay que cerrarla con la X de
        # verdad: `CloseMainWindow` le cierra la consola.
        [void]$app.CloseMainWindow()
        if ($app.WaitForExit(20000)) { Check 'se cierra con 0' ($app.ExitCode -eq 0) ('{0:n0} ms' -f $closing.Elapsed.TotalMilliseconds) }
        else { Check 'se cierra en 20 s' $false; $app.Kill($true) }
        $left = @($kids | Where-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
        Check 'no queda ningún hijo' ($left.Count -eq 0) "$($left.Count) de $($kids.Count)"
    } else { Check 'la app sigue abierta al acabar' $false "código $($app.ExitCode)" }
    Get-Content "$dir/err.txt" | Select-Object -First 10
    if (Test-Path "$dir/datos/crash.log") { Check 'no hay crash.log' $false; Get-Content "$dir/datos/crash.log" }
}
(Get-Date).ToString('o') | Set-Content $last
$took = @(Get-Content $log | Where-Object { $_ -match '^render .*took_us=(\d+)' } | ForEach-Object { [int]$Matches[1] } | Sort-Object)
$open = (Get-Content $log | Select-String '^mark name=open at_ms=([\d.]+)').Matches.Groups[1].Value
'ventana abierta en {0} ms; {1} renders, mediana {2:n1} ms, percentil 99 {3:n1}, máximo {4:n1}' -f $open, $took.Count, ($took[[int]($took.Count / 2)] / 1000), ($took[[int]($took.Count * 0.99 - 0.5)] / 1000), ($took[-1] / 1000)
if (-not $done -or $count.bad) { "guion con fallos: $($count.bad) mal, completo $done"; exit 1 }
'guion completo, sin fallos'
