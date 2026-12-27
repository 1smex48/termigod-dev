#Requires -Version 7.0
param(
    [string]$Tag = 'm',
    [switch]$Debug,
    [int]$SettleSec = 20,
    [int]$IdleSec = 60,
    [int]$KeyCount = 60,
    [string]$ExtraEnv = ''
)
# El prototipo no está en esta copia: este guion se conserva como referencia. Mide: arranque, CPU y memoria en reposo (terminal con foco y
# editor con foco) y latencia de tecla a fotograma con teclas enviadas por
# PostMessage. Todo sobre el proceso de la app; el shell (pwsh) y su conhost
# se informan aparte.
#
# Uso, desde la carpeta del prototipo y tras `cargo build --release`:
#   pwsh tools\measure.ps1
# Tarda unos dos minutos y medio y le quita el foco a la ventana que lo tenga.
# No toques el teclado ni el ratón mientras mide. Registros: state\medidas\.
$tools = $PSScriptRoot
$root = Split-Path $PSScriptRoot -Parent
$sp = Join-Path $root 'state\medidas'
New-Item -ItemType Directory -Force $sp | Out-Null
$exe = if ($Debug) { "$root\target\debug\s1-gpui-kit.exe" } else { "$root\target\release\s1-gpui-kit.exe" }
$perf = "$sp\$Tag-perf.log"
$cores = [Environment]::ProcessorCount
. "$tools\ciclos.ps1"
function Get-Sample($p) {
    $p.Refresh()
    [pscustomobject]@{ Cpu = $p.TotalProcessorTime.TotalSeconds; Ws = $p.WorkingSet64; Private = $p.PrivateMemorySize64; Threads = $p.Threads.Count; Handles = $p.HandleCount; Cycles = [S1Cycles]::ProcessCycles($p.Handle) }
}
function Measure-Idle($p, [int]$seconds, [string]$label) {
    $a = Get-Sample $p
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $seconds
    $b = Get-Sample $p
    $wall = $sw.Elapsed.TotalSeconds
    $cpu = $b.Cpu - $a.Cpu; $exact = if ($a.Cycles -lt 0 -or $b.Cycles -lt 0) { [double]::NaN } else { ($b.Cycles - $a.Cycles) / $cyclesPerSecond }
    "{0}: {1:n3} s de CPU en {2:n1} s -> {3:n2} % de un núcleo, {4:n3} % de la máquina ({5} núcleos lógicos). Memoria: conjunto de trabajo {6:n1} MB, privada {7:n1} MB. Hilos {8}, handles {9}. Por ciclos de procesador, que es la cifra que vale (ver tools\ciclos.ps1): {10:n3} s -> {11:n2} % de un núcleo, {12:n3} % de la máquina" -f $label, $cpu, $wall, (100 * $cpu / $wall), (100 * $cpu / $wall / $cores), $cores, ($b.Ws / 1MB), ($b.Private / 1MB), $b.Threads, $b.Handles, $exact, (100 * $exact / $wall), (100 * $exact / $wall / $cores)
}
function Get-Stats([double[]]$values, [string]$label) {
    if ($null -eq $values -or $values.Count -eq 0) { return "${label}: sin muestras" }
    $s = $values | Sort-Object
    $pick = { param($f) $s[[int][Math]::Round(($s.Count - 1) * $f)] }
    "{0}: n={1} mín={2:n2} p50={3:n2} p95={4:n2} p99={5:n2} máx={6:n2} ms" -f $label, $s.Count, ($s[0] / 1000), ((& $pick 0.5) / 1000), ((& $pick 0.95) / 1000), ((& $pick 0.99) / 1000), ($s[-1] / 1000)
}

$env:S1_SCRIPT = "wait:500;layout:terminal-first;wait:$(($SettleSec + $IdleSec + 2) * 1000);layout:editor-first;wait:1000;focus:editor"
$env:S1_PERF_LOG = $perf
foreach ($pair in ($ExtraEnv -split ';' | Where-Object { $_ })) { $k, $v = $pair -split '=', 2; Set-Item "Env:$k" $v }
$started = Get-Date
$p = Start-Process -FilePath $exe -WorkingDirectory $root -RedirectStandardError "$sp\$Tag.err" -RedirectStandardOutput "$sp\$Tag.out" -PassThru
Remove-Item Env:S1_SCRIPT, Env:S1_PERF_LOG -ErrorAction SilentlyContinue
foreach ($pair in ($ExtraEnv -split ';' | Where-Object { $_ })) { $k, $v = $pair -split '=', 2; Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
"pid=$($p.Id) exe=$exe; ciclos por segundo: $('{0:n0}' -f ($cyclesPerSecond / 1e6)) millones, $cyclesSource"

# GPUI limita a unos 30 fotogramas por segundo las ventanas que no están
# delante, así que la medida solo vale con la ventana activa. Se trae al
# frente a los 3 s y el resumen apunta en cada fase si seguía delante. Eso le
# quita el foco a la ventana que lo tuviera y puede mandarle una pulsación
# de Alt (ver ventana.ps1).
$sw = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds 3
try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action front } catch { "ventana: $_" }
$rest = $SettleSec * 1000 - $sw.ElapsedMilliseconds
if ($rest -gt 0) { Start-Sleep -Milliseconds $rest }
$settled = Get-Sample $p
"tras {0} s de arranque: {1:n2} s de CPU acumulada, conjunto de trabajo {2:n1} MB, privada {3:n1} MB" -f $SettleSec, $settled.Cpu, ($settled.Ws / 1MB), ($settled.Private / 1MB)
Measure-Idle $p $IdleSec 'reposo, foco en el terminal'
try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action info } catch { "ventana: $_" }

# Procesos hijos (shell y conhost), aparte.
Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" | ForEach-Object {
    $child = Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue
    if ($child) { "  hijo {0} (pid {1}): conjunto de trabajo {2:n1} MB" -f $child.Name, $child.Id, ($child.WorkingSet64 / 1MB) }
}

# El guion cambia ahora a 'editor primero' con el foco en el editor (cursor parpadeando).
Start-Sleep -Seconds 5
Measure-Idle $p 30 'reposo, foco en el editor (cursor parpadeando)'
try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action info } catch { "ventana: $_" }

# Latencia: vuelve el foco al terminal no es posible desde fuera, así que se
# relanza el proceso solo para teclas.
Stop-Process -Id $p.Id -Force
Start-Sleep -Milliseconds 500
$perfKeys = "$sp\$Tag-keys-perf.log"
$env:S1_SCRIPT = 'wait:500;layout:terminal-first'
$env:S1_PERF_LOG = $perfKeys
$p = Start-Process -FilePath $exe -WorkingDirectory $root -RedirectStandardError "$sp\$Tag-keys.err" -RedirectStandardOutput "$sp\$Tag-keys.out" -PassThru
Remove-Item Env:S1_SCRIPT, Env:S1_PERF_LOG -ErrorAction SilentlyContinue
$sw = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds 3
try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action front } catch { "ventana: $_" }
$rest = 6000 - $sw.ElapsedMilliseconds
if ($rest -gt 0) { Start-Sleep -Milliseconds $rest }
& "$tools\keys.ps1" -ProcessId $p.Id -Keys 'x' -Repeat $KeyCount -DelayMs 120
& "$tools\keys.ps1" -ProcessId $p.Id -Keys 'BACK' -Repeat $KeyCount -DelayMs 120
try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action info } catch { "ventana: $_" }
Start-Sleep -Milliseconds 500
Stop-Process -Id $p.Id -Force

'--- arranque (primer proceso)'
Get-Content $perf | Where-Object { $_ -match '^startup' }
'--- ticks en reposo con foco en el terminal (suma de los segundos de la ventana de medida)'
$ticks = Get-Content $perf | Where-Object { $_ -match '^tick' } | ForEach-Object {
    if ($_ -match 's=(\d+) term_paints=(\d+) ws_renders=(\d+) pty_reads=(\d+)') { [pscustomobject]@{ S = [int]$Matches[1]; Paints = [int]$Matches[2]; Renders = [int]$Matches[3]; Reads = [int]$Matches[4] } }
}
$idle = $ticks | Where-Object { $_.S -gt $SettleSec -and $_.S -le ($SettleSec + $IdleSec) }
"segundos={0} pintados_terminal={1} renders_ventana={2} lecturas_pty={3}" -f $idle.Count, ($idle | Measure-Object Paints -Sum).Sum, ($idle | Measure-Object Renders -Sum).Sum, ($idle | Measure-Object Reads -Sum).Sum
$editorIdle = $ticks | Where-Object { $_.S -gt ($SettleSec + $IdleSec + 8) -and $_.S -le ($SettleSec + $IdleSec + 36) }
"con foco en el editor: segundos={0} renders_ventana={1}" -f $editorIdle.Count, ($editorIdle | Measure-Object Renders -Sum).Sum
'--- latencia de tecla'
$keys = Get-Content $perfKeys | Where-Object { $_ -match '^key' } | ForEach-Object {
    if ($_ -match 'write_us=(\d+) read_us=(\d+) paint_us=(\d+) next_frame_us=(\d+)') { [pscustomobject]@{ Write = [double]$Matches[1]; Read = [double]$Matches[2]; Paint = [double]$Matches[3]; Next = [double]$Matches[4] } }
}
Get-Stats ($keys | ForEach-Object { $_.Write }) 'tecla -> escrita en el PTY'
Get-Stats ($keys | ForEach-Object { $_.Read }) 'tecla -> eco leído y aplicado'
Get-Stats ($keys | ForEach-Object { $_.Paint }) 'tecla -> fotograma pintado'
Get-Stats ($keys | ForEach-Object { $_.Next }) 'tecla -> inicio del fotograma siguiente'
Get-Stats ($keys | ForEach-Object { $_.Paint - $_.Read }) 'eco leído -> fotograma pintado'
'--- arranque (segundo proceso)'
Get-Content $perfKeys | Where-Object { $_ -match '^startup' }
