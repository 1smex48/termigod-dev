#Requires -Version 7.0
param(
    # Cuántas ventanas de 10 s dura la tercera prueba.
    [int]$Windows = 6
)
# Comprueba, sin la app, cuál de los dos contadores de CPU de Windows vale
# para una carga como la de GPUI en reposo (ver ciclos.ps1). Tres pruebas:
#
#   1. Un proceso que gira sin parar. Los dos contadores tienen que dar lo
#      mismo: un núcleo entero.
#   2. Un proceso dormido. Los dos tienen que dar casi cero.
#   3. Un hilo que hace lo que los de GPUI en reposo: espera cada refresco de
#      pantalla con DwmFlush y gira 40 microsegundos de reloj. No es una
#      cantidad fija de trabajo: es tiempo. Si nadie lo interrumpe, el hilo
#      ocupa un núcleo al menos ese tiempo en cada refresco, y eso se sabe de
#      antemano. El contador que valga tiene que dar en todas las ventanas
#      algo más que ese mínimo; lo de más es lo que cuesta la espera, y
#      cambia con lo que haga el resto de la máquina (ver
#      comprobar-despertar.ps1).
#
# Tarda minuto y medio. No abre ventanas ni toca la app. El proceso de la
# prueba 1 se para solo a los 30 s aunque a este guion lo maten a la fuerza.
#
# Uso, desde la carpeta del prototipo:
#   pwsh tools\comprobar-ciclos.ps1
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\ciclos.ps1"
Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
public static class S1Emulation {
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    public static volatile bool Stop;
    public static volatile uint ThreadId;
    static long wakes, failed;
    public static long Wakes { get { return Interlocked.Read(ref wakes); } }
    // Esperas en las que DwmFlush devolvió un error: sin compositor el hilo
    // giraría sin esperar y la prueba no valdría.
    public static long Failed { get { return Interlocked.Read(ref failed); } }
    // Espera cada refresco y gira `spinMicros` microsegundos, hasta que Stop sea true.
    static void Run(int spinMicros) {
        ThreadId = GetCurrentThreadId();
        long spin = Stopwatch.Frequency * spinMicros / 1000000;
        while (!Stop) {
            if (DwmFlush() != 0) Interlocked.Increment(ref failed);
            long end = Stopwatch.GetTimestamp() + spin;
            while (Stopwatch.GetTimestamp() < end) { }
            Interlocked.Increment(ref wakes);
        }
    }
    public static Thread Start(int spinMicros) {
        // Se ponen a cero por si el guion se ejecuta dos veces en la misma sesión.
        Stop = false; ThreadId = 0; Interlocked.Exchange(ref wakes, 0); Interlocked.Exchange(ref failed, 0);
        var t = new Thread(() => Run(spinMicros));
        t.IsBackground = true; t.Start(); return t;
    }
}
'@
$mhz = [Microsoft.Win32.Registry]::GetValue('HKEY_LOCAL_MACHINE\HARDWARE\DESCRIPTION\System\CentralProcessor\0', '~MHz', $null)
"fecha: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
Add-Type -AssemblyName System.Windows.Forms
$power = [System.Windows.Forms.SystemInformation]::PowerStatus
# El plan es un dato de contexto: si no se puede leer, la comprobación sigue.
$plan = try { $scheme = "$(powercfg /getactivescheme 2>$null)"; if ($LASTEXITCODE -eq 0 -and $scheme -match '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}.*$') { $Matches[0] -replace '\s+', ' ' } else { 'n/d' } } catch { 'n/d' }
'corriente: {0}; batería al {1:n0} %; plan de energía: {2}' -f $(if ($power.PowerLineStatus -eq 'Online') { 'enchufado' } else { 'sin enchufar' }), ($power.BatteryLifePercent * 100), $plan
'ciclos por segundo: {0:n0} millones, {1}; frecuencia del reloj de ciclos (TSC) según el registro de Windows: {2} MHz' -f ($cyclesPerSecond / 1e6), $cyclesSource, $mhz

function Measure-Child([string]$label, [string]$code, [int]$seconds) {
    $child = Start-Process pwsh -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile', '-Command', $code
    try {
        Start-Sleep -Seconds 4   # el arranque de pwsh no se mide
        $child.Refresh(); $c0 = [S1Cycles]::ProcessCycles($child.Handle); $t0 = $child.TotalProcessorTime.TotalSeconds
        $sw = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $seconds
        $child.Refresh(); $c1 = [S1Cycles]::ProcessCycles($child.Handle); $t1 = $child.TotalProcessorTime.TotalSeconds
        $wall = $sw.Elapsed.TotalSeconds
        if ($child.HasExited) { throw "el proceso de la prueba «$label» terminó antes de tiempo" }
        '{0}, {1:n1} s: por ciclos {2:n1} ms ({3:n2} % de un núcleo); por el contador de tiempos {4:n1} ms ({5:n2} %)' -f $label, $wall, (($c1 - $c0) / $cyclesPerSecond * 1000), (($c1 - $c0) / $cyclesPerSecond / $wall * 100), (($t1 - $t0) * 1000), (($t1 - $t0) / $wall * 100)
    } finally { try { $child.Kill() } catch { } }
}
# El que gira lleva su propio final: si matan a este guion, no queda un
# proceso invisible ocupando un núcleo y falseando las medidas de después.
Measure-Child '1. proceso que gira sin parar' '$sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt 30) { }' 10
Measure-Child '2. proceso dormido' 'Start-Sleep -Seconds 600' 10

$spinMicros = 40
[void][S1Emulation]::Start($spinMicros)
try {
    Start-Sleep -Seconds 2
    $id = [S1Emulation]::ThreadId
    if (-not $id) { throw 'el hilo de la prueba 3 no arrancó' }
    $me = Get-Process -Id $PID
    function Get-Sample {
        $me.Refresh()
        $steps = ($me.Threads | Where-Object Id -eq $id | Select-Object -First 1).TotalProcessorTime.TotalSeconds
        @{ at = [Diagnostics.Stopwatch]::GetTimestamp(); cycles = [S1Cycles]::ThreadCycles($id); steps = $steps; wakes = [S1Emulation]::Wakes }
    }
    "3. hilo que espera cada refresco y gira $spinMicros microsegundos, en ventanas de 10 s:"
    $a = Get-Sample
    for ($i = 1; $i -le $Windows; $i++) {
        Start-Sleep -Seconds 10
        $b = Get-Sample
        if ([S1Emulation]::Failed) { throw "DwmFlush falló $([S1Emulation]::Failed) veces: sin compositor esta prueba no vale" }
        $sec = ($b.at - $a.at) / [double][Diagnostics.Stopwatch]::Frequency
        $wakes = $b.wakes - $a.wakes
        '   ventana {0}: {1} despertares ({2:n1}/s); mínimo sabido {3:n1} ms; por ciclos {4:n1} ms ({5:n2} % de un núcleo); por el contador de tiempos {6:n1} ms ({7:n2} %)' -f $i, $wakes, ($wakes / $sec), ($wakes * $spinMicros / 1000), (($b.cycles - $a.cycles) / $cyclesPerSecond * 1000), (($b.cycles - $a.cycles) / $cyclesPerSecond / $sec * 100), (($b.steps - $a.steps) * 1000), (($b.steps - $a.steps) / $sec * 100)
        $a = $b
    }
} finally { [S1Emulation]::Stop = $true }
