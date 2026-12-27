#Requires -Version 7.0
param(
    # Cuántas ventanas de medida y cuántos segundos dura cada una.
    [int]$Windows = 30,
    [int]$WindowSec = 10,
    [string]$Tag = 'reposo',
    # Si se indica, cambia antes la frecuencia de la pantalla (tools\pantalla.ps1)
    # y al acabar vuelve a poner la que había.
    [int]$Hz = 0,
    # Si se indica, la app solo puede usar los núcleos de esa clase.
    [ValidateSet('', 'rendimiento', 'eficiencia')][string]$Cores = '',
    # Carga aparte, por tramos «primera-última:hilos» separados por comas. Con
    # '9-16:1,17-24:4' gira sin parar un hilo de este guion durante las
    # ventanas 9 a 16 y cuatro durante las ventanas 17 a 24.
    [string]$Load = '',
    # Procesos a los que el guion puede volver a quitarles el primer plano si
    # una ventana acaba sin la app delante: nombres separados por comas, sin
    # «.exe», por ejemplo 'claude'. A cualquier otra aplicación no se lo quita.
    [string[]]$ReclaimFrom = @()
)
# La app es el prototipo, que no está en esta copia: este guion se conserva como referencia. Mide su CPU en reposo en ventanas cortas, para ver lo que una
# sola medida de 60 s (measure.ps1) no enseña: cuánto varía. Las ventanas no
# van pegadas: entre una y otra queda algo más de un segundo sin medir.
#
# Lanza la app de release con el foco en el terminal, la pone delante, espera
# 20 s y apunta en cada ventana la CPU del proceso y la de sus hilos `main` y
# `VSyncProvider`, con los dos contadores de Windows a la vez:
#
#   ciclos:  el contador de ciclos de procesador. Es el que vale. Mide tiempo
#            ocupando un núcleo, no trabajo hecho.
#   pasos:   el contador de tiempos, que avanza en pasos de 15,6 ms. Con esta
#            carga engaña; se apunta al lado para poder compararlo.
#            `modo_núcleo` es la parte de ese tiempo pasada dentro de Windows.
#
# tools\ciclos.ps1 explica la diferencia.
#
# Cada ventana apunta también cuánto estuvo ocupada la máquina entera (según
# GetSystemTimes; orientativo) y cuántos hilos de carga giraban. La carga son
# hilos de este mismo guion, no procesos aparte: no abren ventana, así que no
# le quitan el primer plano a la app, y mueren con el guion.
#
# Entre ventana y ventana, fuera del tiempo medido, apunta si la ventana
# sigue delante y cuenta durante un segundo cuántas veces vuelve DwmFlush,
# que espera al siguiente refresco de pantalla, cuántos ciclos le cuesta a
# este guion cada espera y en qué clase de núcleo despierta. Ese coste sirve
# de testigo: si sube a la vez que el de la app, lo que ha cambiado es el
# procesador, no la app. El foco se mira al acabar cada ventana y justo antes
# de empezar la siguiente: una pérdida a mitad de ventana que se recupere
# sola no se ve. Las ventanas que empiezan o acaban sin la app delante, o sin
# que se pueda leer si lo está, no entran en los resúmenes. Si al acabar una
# ventana el primer plano lo tiene un proceso de -ReclaimFrom, otra ventana
# de la propia app o ninguna ventana, se apunta cuál y el guion vuelve a
# poner la app delante para no perder el resto de la serie; antes vuelve a
# mirar, por si entretanto lo ha tomado otra aplicación. Si lo tiene
# cualquier otra aplicación, se apunta «otra aplicación», sin su nombre, y no
# se le quita: lo más probable es que alguien esté usando el equipo. Cuenta
# igual la ventana tras la que otra aplicación lo toma antes de que el guion
# lo recupere. A la segunda ventana seguida perdida así, la serie se corta y
# el guion acaba con error, con lo medido hasta entonces guardado y resumido.
#
# Al acabar cierra la app a la fuerza. Deja en state\medidas\ el registro
# <Tag>.txt, el de la app <Tag>-perf.log y su consola <Tag>.out y <Tag>.err.
#
# No toques el teclado ni el ratón mientras mide, y cierra antes otras copias
# de la app. Al arrancar le quita el foco a la ventana que lo tenga, sea de
# quien sea, hasta dos veces, y después cada vez que recupera el primer plano
# (tools\ventana.ps1). Entre que el guion mira quién lo tiene y lo recupera
# pasan unos milisegundos, y un cuarto de segundo más si Windows no lo permite
# a la primera: si otra aplicación lo toma justo entonces, se lo quita
# también. Cada una de esas veces puede enviar una pulsación suelta de Alt a
# la ventana que estaba delante, y lo que se teclee justo entonces cae en el
# terminal de la app. Como measure.ps1, deja «Terminal primero» como
# disposición activa en state\layouts.json.
#
# Si a este guion lo matan a la fuerza, no limpia: la app se queda abierta,
# y con -Hz la pantalla se queda en esa frecuencia hasta reiniciar o hasta
# `pwsh tools\pantalla.ps1 -Hz <la de antes>`.
#
# Uso, desde la carpeta del prototipo y tras `cargo build --release`:
#   pwsh tools\reposo.ps1 -Windows 30
#   pwsh tools\reposo.ps1 -Windows 24 -Hz 60 -Tag reposo-60
#   pwsh tools\reposo.ps1 -Windows 30 -Load '9-16:1,17-24:4' -Tag reposo-carga
#   pwsh tools\reposo.ps1 -Windows 10 -Cores rendimiento -Tag reposo-rendimiento
#   pwsh tools\reposo.ps1 -Windows 30 -ReclaimFrom claude
$ErrorActionPreference = 'Stop'
$tools = $PSScriptRoot
$root = Split-Path $PSScriptRoot -Parent
$sp = Join-Path $root 'state\medidas'
New-Item -ItemType Directory -Force $sp | Out-Null
$phases = @($Load -split ',' | Where-Object { $_.Trim() } | ForEach-Object {
    if ($_.Trim() -notmatch '^(\d+)-(\d+):(\d+)$') { throw "tramo de carga mal escrito: «$_». Se espera primera-última:hilos, por ejemplo 9-16:1" }
    [pscustomobject]@{ From = [int]$Matches[1]; To = [int]$Matches[2]; Threads = [int]$Matches[3] }
} | Sort-Object From)
$last = 0
foreach ($phase in $phases) {
    if ($phase.From -le $last -or $phase.To -lt $phase.From -or $phase.To -gt $Windows -or $phase.Threads -lt 1) { throw "tramo de carga no válido: $($phase.From)-$($phase.To):$($phase.Threads). Los tramos van de 1 a -Windows, sin pisarse, y con un hilo al menos" }
    $last = $phase.To
}
. "$tools\ciclos.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
public static class S1Idle {
    [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
    [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr h, out IntPtr text);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentThread();
    [DllImport("kernel32.dll")] static extern uint GetCurrentProcessorNumber();
    [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr h, out ulong cycles);
    [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    // Nombre del proceso dueño de la ventana que está en primer plano.
    public static string ForegroundProcess() {
        IntPtr hwnd = GetForegroundWindow();
        if (hwnd == IntPtr.Zero) return "ninguna ventana";
        uint pid; GetWindowThreadProcessId(hwnd, out pid);
        try { return Process.GetProcessById((int)pid).ProcessName; } catch { return "proceso " + pid; }
    }
    // Nombre que el propio programa le puso al hilo; vacío si no tiene.
    public static string ThreadName(uint id) {
        IntPtr h = OpenThread(0x0800, false, id);
        if (h == IntPtr.Zero) return "";
        try {
            IntPtr text;
            if (GetThreadDescription(h, out text) < 0) return "";
            string name = Marshal.PtrToStringUni(text); LocalFree(text); return name ?? "";
        } finally { CloseHandle(h); }
    }
    // Tiempo de inactividad y tiempo total de todos los procesadores juntos,
    // en unidades de 100 ns; -1 si no se pueden leer. El tiempo de núcleo
    // que da Windows ya incluye el de inactividad.
    public static double[] SystemTimes() {
        long idle, kernel, user;
        return GetSystemTimes(out idle, out kernel, out user) ? new double[] { idle, kernel + user } : new double[] { -1, -1 };
    }
    static volatile bool loadStop;
    static int loadAlive;
    // Hilos de carga que están girando ahora mismo.
    public static int LoadThreads { get { return Volatile.Read(ref loadAlive); } }
    // Arranca `n` hilos de este proceso que giran sin parar hasta StopLoad.
    // Son hilos de fondo: si el proceso termina, terminan con él.
    public static void StartLoad(int n) {
        loadStop = false;
        for (int i = 0; i < n; i++) {
            var t = new Thread(() => {
                Interlocked.Increment(ref loadAlive);
                try { while (!loadStop) { } } finally { Interlocked.Decrement(ref loadAlive); }
            });
            t.IsBackground = true; t.Start();
        }
    }
    public static void StopLoad() { loadStop = true; }
    // Cuenta durante `ms` milisegundos cuántas veces vuelve DwmFlush, cuánta
    // CPU le cuesta a este hilo cada espera y cuántas veces despierta en un
    // núcleo de rendimiento (`kinds` es S1Cycles.CoreKinds). La primera
    // espera se descarta: empieza a mitad de un refresco.
    public static string FlushRate(int ms, int[] kinds) {
        DwmFlush();
        ulong c0, c1; QueryThreadCycleTime(GetCurrentThread(), out c0);
        long start = Stopwatch.GetTimestamp(), last = start, limit = start + Stopwatch.Frequency * ms / 1000;
        int n = 0, failed = 0, early = 0, known = 0, fast = 0; double min = 1e9, max = 0;
        while (last < limit && n < 200000) {
            int hr = DwmFlush(); long now = Stopwatch.GetTimestamp();
            uint cpu = GetCurrentProcessorNumber(); int kind = cpu < kinds.Length ? kinds[cpu] : 0;
            if (kind != 0) known++; if (kind == 2) fast++;
            double d = (now - last) * 1000.0 / Stopwatch.Frequency; last = now;
            n++; if (hr != 0) failed++; if (d < 1.0) early++; if (d < min) min = d; if (d > max) max = d;
        }
        QueryThreadCycleTime(GetCurrentThread(), out c1);
        if (n == 0 || last == start) return "dwmflush=sin datos";
        return string.Format("dwmflush={0:0.0}/s fallidas={1} de_menos_de_1ms={2} min={3:0.00}ms max={4:0.00}ms sonda={5:0.0} kciclos/espera en_rendimiento={6}",
            n * (double)Stopwatch.Frequency / (last - start), failed, early, min, max, (c1 - c0) / 1000.0 / n,
            known == n ? string.Format("{0:0} %", 100.0 * fast / n) : "n/d");
    }
}
'@
$exe = "$root\target\release\s1-gpui-kit.exe"
if (-not (Test-Path $exe)) { throw "falta ${exe}: compila antes con cargo build --release" }
if (Get-Process s1-gpui-kit -ErrorAction SilentlyContinue) { throw 'ya hay una copia de la app abierta: ciérrala antes de medir' }
$kinds = [S1Cycles]::CoreKinds()
$allowed = @()
if ($Cores) {
    $want = if ($Cores -eq 'rendimiento') { 2 } else { 1 }
    $allowed = @(0..($kinds.Count - 1) | Where-Object { $kinds[$_] -eq $want })
    if (-not $allowed.Count) { throw "este procesador no dice cuáles son sus núcleos de $Cores" }
}
$lines = [System.Collections.Generic.List[string]]::new()
function Write-Line([string]$text) { $lines.Add($text); $text }
function Save-Log { [IO.File]::WriteAllText("$sp\$Tag.txt", (($lines -join "`n") + "`n")) }
$reclaim = @($ReclaimFrom | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() -replace '\.exe$', '' } | Where-Object { $_ })
$appName = [IO.Path]::GetFileNameWithoutExtension($exe)
# Quién tiene el primer plano, para el registro. El nombre solo se escribe si
# está en -ReclaimFrom: el de cualquier otra aplicación no llega al registro.
function Get-FrontLabel {
    $name = [S1Idle]::ForegroundProcess()
    if ($name -eq 'ninguna ventana' -or $reclaim -contains $name) { $name } elseif ($name -eq $appName) { 'la propia app' } else { 'otra aplicación' }
}
function Get-Summary([double[]]$values, [string]$label) {
    if ($null -eq $values -or $values.Count -eq 0) { return "resumen ${label}: sin ventanas" }
    $s = @($values | Sort-Object); $n = $s.Count
    $median = if ($n % 2) { $s[($n - 1) / 2] } else { ($s[$n / 2 - 1] + $s[$n / 2]) / 2 }
    'resumen {0}: ventanas={1} mínimo={2:n2} mediana={3:n2} media={4:n2} máximo={5:n2} % de un núcleo' -f $label, $n, $s[0], $median, ($s | Measure-Object -Average).Average, $s[-1]
}
# Para los hilos de carga y devuelve una frase con el recuento.
function Stop-Load {
    $alive = [S1Idle]::LoadThreads
    [S1Idle]::StopLoad()
    Start-Sleep -Milliseconds 300
    "carga: parada; giraban $alive hilos y quedan $([S1Idle]::LoadThreads)"
}
$before = 0
$p = $null
$rows = [System.Collections.Generic.List[object]]::new()
$firstAt = 0; $lastAt = 0
$lost = 0; $cut = ''; $startedFront = $true
try {
    $changed = ''
    if ($Hz) {
        if ("$(& "$tools\pantalla.ps1")" -match ' a (\d+) Hz') { $before = [int]$Matches[1] } else { throw 'no se pudo leer la frecuencia actual de la pantalla; no se ha cambiado nada' }
        if ($before -ne $Hz) {
            & "$tools\pantalla.ps1" -Hz $Hz | Out-Null
            $changed = "; frecuencia cambiada de $before a $Hz Hz a las $(Get-Date -Format HH:mm:ss)"
            Start-Sleep -Seconds 20
        }
    }
    Write-Line "fecha: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')$changed"
    Write-Line (& "$tools\pantalla.ps1")
    $power = [System.Windows.Forms.SystemInformation]::PowerStatus
    # El plan es un dato de contexto: si no se puede leer, la medida sigue.
    $plan = try { $scheme = "$(powercfg /getactivescheme 2>$null)"; if ($LASTEXITCODE -eq 0 -and $scheme -match '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}.*$') { $Matches[0] -replace '\s+', ' ' } else { 'n/d' } } catch { 'n/d' }
    Write-Line ('corriente: {0}; batería al {1:n0} %; plan de energía: {2}' -f $(if ($power.PowerLineStatus -eq 'Online') { 'enchufado' } else { 'sin enchufar' }), ($power.BatteryLifePercent * 100), $plan)
    Write-Line ('ciclos por segundo: {0:n0} millones, {1}' -f ($cyclesPerSecond / 1e6), $cyclesSource)
    Write-Line ('procesadores lógicos: {0}; de rendimiento {1} y de eficiencia {2}' -f $kinds.Count, @($kinds | Where-Object { $_ -eq 2 }).Count, @($kinds | Where-Object { $_ -eq 1 }).Count)
    Write-Line "procesos a los que se les puede volver a quitar el primer plano: $(if ($reclaim) { $reclaim -join ', ' } else { 'ninguno' })"
    Remove-Item "$sp\$Tag-perf.log" -ErrorAction SilentlyContinue
    $env:S1_SCRIPT = 'wait:500;layout:terminal-first'
    $env:S1_PERF_LOG = "$sp\$Tag-perf.log"
    try {
        $p = Start-Process -FilePath $exe -WorkingDirectory $root -RedirectStandardError "$sp\$Tag.err" -RedirectStandardOutput "$sp\$Tag.out" -PassThru
    } finally { Remove-Item Env:S1_SCRIPT, Env:S1_PERF_LOG }
    if ($allowed.Count) {
        $mask = [long]0; foreach ($cpu in $allowed) { $mask = $mask -bor ([long]1 -shl $cpu) }
        $p.ProcessorAffinity = [IntPtr]$mask
        Write-Line "la app solo puede usar los núcleos de ${Cores}: procesadores lógicos $($allowed -join ', ')"
    }
    Start-Sleep -Seconds 3
    & "$tools\ventana.ps1" -ProcessId $p.Id -Action front | Out-Null
    Start-Sleep -Seconds 17
    $info = "$(& "$tools\ventana.ps1" -ProcessId $p.Id -Action info)"
    Write-Line $info
    if ($info -notmatch 'delante=True') {
        # Otra ventana se puso delante durante la espera: se intenta una vez más.
        Write-Line "aviso: al acabar la espera tenía el primer plano «$(Get-FrontLabel)»; se vuelve a poner la app delante"
        & "$tools\ventana.ps1" -ProcessId $p.Id -Action front | Out-Null
        Start-Sleep -Seconds 5
        $info = "$(& "$tools\ventana.ps1" -ProcessId $p.Id -Action info)"
        Write-Line $info
        if ($info -notmatch 'delante=True') { throw "la ventana de la app no está delante al empezar a medir: tiene el primer plano «$(Get-FrontLabel)»" }
    }
    # Los dos hilos se buscan una vez: nacen al arrancar y viven lo que la app.
    $p.Refresh()
    $mainIds = @($p.Threads | Where-Object { [S1Idle]::ThreadName($_.Id) -eq 'main' } | ForEach-Object Id)
    $vsyncIds = @($p.Threads | Where-Object { [S1Idle]::ThreadName($_.Id) -eq 'VSyncProvider' } | ForEach-Object Id)
    if ($mainIds.Count -ne 1 -or $vsyncIds.Count -ne 1) { Write-Line "aviso: hilos con nombre main=$($mainIds.Count) VSyncProvider=$($vsyncIds.Count); se esperaba uno de cada, y sus columnas saldrán como n/d" }
    $mainId = if ($mainIds.Count -eq 1) { $mainIds[0] } else { 0 }
    $vsyncId = if ($vsyncIds.Count -eq 1) { $vsyncIds[0] } else { 0 }
    function Get-Sample {
        $p.Refresh()
        $system = [S1Idle]::SystemTimes()
        $s = @{
            at = [Diagnostics.Stopwatch]::GetTimestamp()
            cycles = [S1Cycles]::ProcessCycles($p.Handle)
            mainCycles = [S1Cycles]::ThreadCycles($mainId); vsyncCycles = [S1Cycles]::ThreadCycles($vsyncId)
            steps = $p.TotalProcessorTime.TotalSeconds; kernel = $p.PrivilegedProcessorTime.TotalSeconds
            mainSteps = -1.0; vsyncSteps = -1.0
            idle = $system[0]; all = $system[1]
        }
        foreach ($t in $p.Threads) {
            # Un hilo puede terminar entre la lista y la lectura.
            try {
                if ($t.Id -eq $mainId) { $s.mainSteps = $t.TotalProcessorTime.TotalSeconds }
                elseif ($t.Id -eq $vsyncId) { $s.vsyncSteps = $t.TotalProcessorTime.TotalSeconds }
            } catch { }
        }
        $s
    }
    # Si la app está delante ahora mismo. Si no se puede leer, se da por que no.
    function Test-AppFront { try { "$(& "$tools\ventana.ps1" -ProcessId $p.Id -Action info)" -match 'delante=True' } catch { $false } }
    # Diferencia entre dos lecturas, o n/d si alguna falló.
    function Format-Delta([double]$from, [double]$to, [double]$scale, [string]$format) {
        if ($from -lt 0 -or $to -lt 0 -or $to -lt $from) { 'n/d' } else { $format -f (($to - $from) * $scale) }
    }
    Write-Line "ventanas de $WindowSec s; ciclos en milisegundos ocupando un núcleo, pasos en segundos, y los dos en % de un núcleo; modo_núcleo es tiempo dentro de Windows; máquina es lo ocupada que estuvo la máquina entera"
    $a = Get-Sample
    $firstAt = $a.at; $lastAt = $a.at
    for ($i = 1; $i -le $Windows; $i++) {
        $phase = $phases | Where-Object From -eq $i
        if ($phase) {
            [S1Idle]::StartLoad($phase.Threads)
            Start-Sleep -Seconds 3   # que el procesador se asiente antes de medir
            Write-Line "$(Get-Date -Format HH:mm:ss) carga: giran sin parar $([S1Idle]::LoadThreads) hilos de este guion"
            # En esos segundos puede haber cambiado quién está delante: se vuelve a mirar.
            $startedFront = Test-AppFront
            $a = Get-Sample
        }
        Start-Sleep -Seconds $WindowSec
        $p.Refresh()
        if ($p.HasExited) { Write-Line "la app se cerró sola (código de salida $($p.ExitCode))"; break }
        $b = Get-Sample
        $lastAt = $b.at
        # La ventana dura lo que de verdad pasó entre las dos lecturas, no $WindowSec.
        $sec = ($b.at - $a.at) / [double][Diagnostics.Stopwatch]::Frequency
        $toMs = 1000 / $cyclesPerSecond
        $cyc = if ($a.cycles -lt 0 -or $b.cycles -lt 0) { $null } else { ($b.cycles - $a.cycles) / $cyclesPerSecond / $sec * 100 }
        $byCycles = if ($null -eq $cyc) { 'ciclos: n/d' } else {
            'ciclos: proceso={0:n1} ms ({1:n2} %) main={2} vsync={3}' -f (($b.cycles - $a.cycles) * $toMs), $cyc, (Format-Delta $a.mainCycles $b.mainCycles $toMs '{0:n1} ms'), (Format-Delta $a.vsyncCycles $b.vsyncCycles $toMs '{0:n1} ms')
        }
        $stp = ($b.steps - $a.steps) / $sec * 100
        $bySteps = 'pasos: proceso={0:n3} s ({1:n2} %) modo_núcleo={2:n3} main={3} vsync={4}' -f ($b.steps - $a.steps), $stp, ($b.kernel - $a.kernel), (Format-Delta $a.mainSteps $b.mainSteps 1 '{0:n3}'), (Format-Delta $a.vsyncSteps $b.vsyncSteps 1 '{0:n3}')
        $busy = if ($a.all -lt 0 -or $b.all -le $a.all) { 'n/d' } else { '{0:n1} %' -f (100 * (1 - ($b.idle - $a.idle) / ($b.all - $a.all))) }
        $front = try { if ("$(& "$tools\ventana.ps1" -ProcessId $p.Id -Action info)" -match 'delante=(\w+)') { $Matches[1] } else { '?' } } catch { '?' }
        $owner = if ($front -eq 'True') { '' } else { Get-FrontLabel }
        $who = if ($owner) { " ($owner)" } elseif (-not $startedFront) { ' (empezó sin ella delante)' } else { '' }
        $load = [S1Idle]::LoadThreads
        $rows.Add([pscustomobject]@{ Front = ($front -eq 'True' -and $startedFront); Load = $load; Cycles = $cyc; Steps = $stp; Sec = $sec })
        Write-Line "$(Get-Date -Format HH:mm:ss) $byCycles | $bySteps | delante=$front$who | máquina=$busy carga=$load | $([S1Idle]::FlushRate(1000, $kinds))"
        if ($phases | Where-Object To -eq $i) {
            Write-Line "$(Get-Date -Format HH:mm:ss) $(Stop-Load)"
            Start-Sleep -Seconds 3   # que la máquina vuelva a quedarse quieta
        }
        if ($front -eq 'True') { $lost = 0 }
        else {
            # Nadie delante, otra ventana de la app o un proceso de -ReclaimFrom: se recupera
            # el primer plano. Desde que se miró han pasado la sonda y, a veces, la parada de
            # la carga: se vuelve a mirar justo antes, para no quitárselo a quien haya llegado
            # después.
            $recover = $owner -eq 'ninguna ventana' -or $owner -eq 'la propia app' -or $reclaim -contains $owner
            if ($recover -and (Get-FrontLabel) -eq 'otra aplicación') {
                $recover = $false
                Write-Line "$(Get-Date -Format HH:mm:ss) aviso: antes de recuperar el primer plano lo tomó otra aplicación; no se le quita"
            }
            if ($recover) {
                $lost = 0
                try { & "$tools\ventana.ps1" -ProcessId $p.Id -Action front | Out-Null; Start-Sleep -Seconds 2 } catch { Write-Line "aviso: no se pudo volver a poner la app delante: $($_.Exception.Message)" }
            } else { $lost++ }   # otra aplicación: no se le quita el primer plano
            if ($lost -ge 2) {
                $cut = 'dos ventanas seguidas perdidas ante otra aplicación: alguien está usando el equipo, y la serie se corta aquí'
                Write-Line "$(Get-Date -Format HH:mm:ss) aviso: $cut"
                break
            }
        }
        # La ventana siguiente solo entra en los resúmenes si empieza con la app delante.
        $startedFront = Test-AppFront
        $a = Get-Sample
    }
} finally {
    if ([S1Idle]::LoadThreads) { $lines.Add("$(Get-Date -Format HH:mm:ss) $(Stop-Load)") }
    if ($p) { try { if (-not $p.HasExited) { $p.Kill() } } catch { Write-Warning "no se pudo cerrar la app: $($_.Exception.Message)" } }
    if ($before) {
        # Se devuelve solo si de verdad cambió: se lee cómo está ahora.
        try {
            $now = if ("$(& "$tools\pantalla.ps1")" -match ' a (\d+) Hz') { [int]$Matches[1] } else { 0 }
            if ($now -ne $before) { & "$tools\pantalla.ps1" -Hz $before | Out-Null; $lines.Add("frecuencia devuelta a $before Hz") }
        } catch { Write-Warning "no se pudo comprobar o devolver la frecuencia de la pantalla; para ponerla a mano: pwsh tools\pantalla.ps1 -Hz ${before}. $($_.Exception.Message)" }
    }
    # Lo medido hasta aquí se guarda aunque algo haya fallado a medias.
    Save-Log
}
Start-Sleep -Milliseconds 500
$used = @($rows | Where-Object Front)
$inside = [double](($rows | Measure-Object Sec -Sum).Sum)
Write-Line ('ventanas: {0} en los resúmenes y {1} apartadas por empezar o acabar sin la app delante; dentro de ventanas, {2:n0} s de los {3:n0} s que duró la serie' -f $used.Count, ($rows.Count - $used.Count), $inside, (($lastAt - $firstAt) / [double][Diagnostics.Stopwatch]::Frequency))
foreach ($group in ($used | Group-Object Load | Sort-Object { [int]$_.Name })) {
    $label = if ([int]$group.Name) { "con $($group.Name) hilos girando" } else { 'sin carga' }
    Write-Line (Get-Summary @($group.Group | Where-Object { $null -ne $_.Cycles } | ForEach-Object Cycles) "por ciclos, $label")
    Write-Line (Get-Summary @($group.Group | ForEach-Object Steps) "por pasos, $label")
}
$ticks = @(Get-Content "$sp\$Tag-perf.log" -ErrorAction SilentlyContinue | Where-Object { $_ -match '^tick s=\d+' })
$late = @($ticks | Where-Object { [int]($_ -replace '^tick s=(\d+).*', '$1') -gt 20 })
function Get-Sum($rows, [string]$field) { [int](($rows | ForEach-Object { [int]($_ -replace ".*$field=(\d+).*", '$1') } | Measure-Object -Sum).Sum) }
foreach ($part in @(@{ rows = $ticks; label = 'vida entera' }, @{ rows = $late; label = 'tras los 20 s de arranque' })) {
    Write-Line ('registro de la app, {0}: segundos={1} renders_ventana={2} pintados_terminal={3} lecturas_pty={4}' -f $part.label, $part.rows.Count, (Get-Sum $part.rows 'ws_renders'), (Get-Sum $part.rows 'term_paints'), (Get-Sum $part.rows 'pty_reads'))
}
Save-Log
if ($cut) { throw $cut }
