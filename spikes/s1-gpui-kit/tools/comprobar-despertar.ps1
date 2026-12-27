#Requires -Version 7.0
param(
    # Despertares por pasada: a 240 Hz, 1200 son cinco segundos.
    [int]$Wakes = 1200,
    # Vueltas del cálculo fijo que el hilo hace en cada despertar.
    [int]$WorkSize = 8000
)
# Mide, sin la app, en qué clase de núcleo despierta un hilo que espera cada
# refresco de pantalla y cuánto tarda en él un cálculo fijo, con la máquina
# quieta y con otros programas girando (ver ciclos.ps1). No dice por qué el
# núcleo va más despacio o más deprisa.
#
# Un hilo espera cada refresco con DwmFlush, como los de GPUI en reposo, y
# hace siempre el mismo cálculo. Se apunta en qué clase de núcleo despertó
# (de rendimiento o de eficiencia; se mira nada más volver de la espera),
# cuántas veces acabó el cálculo en otro procesador, cuánto tardó el cálculo
# por el reloj y cuánto tiempo ocupó un núcleo el hilo entero, por ciclos. Se
# repite con la máquina quieta, con uno y con cuatro procesos girando, y con
# el hilo fijado a un núcleo de cada clase. La salida apunta si el portátil
# está enchufado y el plan de energía: Windows trata distinto al procesador
# con batería.
#
# Solo tiene sentido en un procesador híbrido. Tarda minuto y medio. No abre
# ventanas ni toca la app. Los procesos que giran se paran solos a los 40 s
# aunque a este guion lo maten a la fuerza.
#
# Uso, desde la carpeta del prototipo y con la máquina quieta:
#   pwsh tools\comprobar-despertar.ps1
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\ciclos.ps1"
Add-Type @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Threading;
public static class S1Wake {
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentThread();
    [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr h, out ulong cycles);
    [DllImport("kernel32.dll")] static extern uint GetCurrentProcessorNumber();
    [DllImport("kernel32.dll")] static extern UIntPtr SetThreadAffinityMask(IntPtr h, UIntPtr mask);
    [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
    static readonly string[] KindName = { "clase desconocida", "eficiencia", "rendimiento" };
    // El cálculo fijo: siempre las mismas operaciones, sin memoria ni
    // llamadas. Lo que tarda solo depende de lo rápido que vaya el núcleo: no
    // se parece al trabajo de la app, que sí toca memoria y entra en Windows.
    [MethodImpl(MethodImplOptions.NoInlining | MethodImplOptions.AggressiveOptimization)]
    static ulong Work(int n) { ulong x = 88172645463325252UL; for (int i = 0; i < n; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; } return x; }
    static double Micros(long ticks) { return ticks * 1e6 / Stopwatch.Frequency; }
    static double Median(List<double> v) { if (v.Count == 0) return double.NaN; v.Sort(); return v[v.Count / 2]; }
    // Lo que tarda el cálculo con el hilo girando sin esperas durante `ms`
    // milisegundos, fijado al procesador lógico `cpu`.
    public static string Spin(int cpu, int size, int ms) {
        string line = "sin datos";
        var t = new Thread(() => {
            if (SetThreadAffinityMask(GetCurrentThread(), (UIntPtr)(1UL << cpu)) == UIntPtr.Zero) { line = "no se pudo fijar el hilo"; return; }
            long warm = Stopwatch.GetTimestamp() + Stopwatch.Frequency * 30 / 1000;
            while (Stopwatch.GetTimestamp() < warm) Work(size);
            var d = new List<double>(); long end = Stopwatch.GetTimestamp() + Stopwatch.Frequency * ms / 1000;
            while (true) { long s = Stopwatch.GetTimestamp(); Work(size); long e = Stopwatch.GetTimestamp(); d.Add(Micros(e - s)); if (e >= end) break; }
            line = string.Format("{0:0.0} us (mediana de {1} veces)", Median(d), d.Count);
        });
        t.Start(); t.Join(); return line;
    }
    // Espera `wakes` refrescos y tras cada uno hace el cálculo `chunks` veces
    // seguidas. `pin` fija el hilo a un procesador lógico; -1 lo deja libre.
    // `kinds` es la clase de cada procesador lógico (S1Cycles.CoreKinds).
    public static string[] Run(int wakes, int size, int chunks, int pin, int[] kinds, double cyclesPerSecond) {
        var o = new List<string>();
        var t = new Thread(() => {
            if (pin >= 0 && SetThreadAffinityMask(GetCurrentThread(), (UIntPtr)(1UL << pin)) == UIntPtr.Zero) { o.Add("  no se pudo fijar el hilo"); return; }
            // Que el compilador deje lista la versión rápida del cálculo antes de medir.
            for (int i = 0; i < 2000; i++) Work(size);
            Thread.Sleep(300);
            var time = new List<double>[3][]; var count = new int[3];
            for (int kind = 0; kind < 3; kind++) { time[kind] = new List<double>[chunks]; for (int k = 0; k < chunks; k++) time[kind][k] = new List<double>(); }
            int failed = 0, moved = 0; long[] ts = new long[chunks + 1];
            for (int i = 0; i < 20; i++) DwmFlush();
            long idle0, kernel0, user0, idle1, kernel1, user1; GetSystemTimes(out idle0, out kernel0, out user0);
            ulong c0, c1; QueryThreadCycleTime(GetCurrentThread(), out c0); long start = Stopwatch.GetTimestamp();
            for (int i = 0; i < wakes; i++) {
                if (DwmFlush() != 0) failed++;
                // La clase es la del procesador en que despierta; si al acabar
                // el cálculo el hilo está en otro, se cuenta aparte.
                uint cpu = GetCurrentProcessorNumber();
                ts[0] = Stopwatch.GetTimestamp();
                for (int k = 0; k < chunks; k++) { Work(size); ts[k + 1] = Stopwatch.GetTimestamp(); }
                if (GetCurrentProcessorNumber() != cpu) moved++;
                int where = cpu < kinds.Length ? kinds[cpu] : 0;
                count[where]++; for (int k = 0; k < chunks; k++) time[where][k].Add(Micros(ts[k + 1] - ts[k]));
            }
            QueryThreadCycleTime(GetCurrentThread(), out c1); long stop = Stopwatch.GetTimestamp(); GetSystemTimes(out idle1, out kernel1, out user1);
            double sec = (stop - start) / (double)Stopwatch.Frequency, busy = (c1 - c0) / cyclesPerSecond;
            // El tiempo de núcleo de GetSystemTimes incluye el de inactividad.
            double all = (kernel1 - kernel0) + (user1 - user0);
            o.Add(string.Format("  {0} despertares en {1:0.00} s ({2:0.0}/s), esperas fallidas {3}; el hilo entero ocupó un núcleo {4:0.0} ms: {5:0.00} % de un núcleo, {6:0.0} us por despertar; máquina ocupada al {7:0.0} %; acabó el cálculo en otro procesador {8} veces",
                wakes, sec, wakes / sec, failed, busy * 1e3, busy / sec * 100, busy * 1e6 / wakes, all > 0 ? 100.0 * (1 - (idle1 - idle0) / all) : double.NaN, moved));
            for (int kind = 2; kind >= 0; kind--) {
                if (count[kind] == 0) continue;
                var parts = new List<string>(); for (int k = 0; k < chunks; k++) parts.Add(Median(time[kind][k]).ToString("0.0"));
                o.Add(string.Format("  despertó en núcleos de {0} {1} veces ({2:0} %); el cálculo tardó {3} us (mediana{4})",
                    KindName[kind], count[kind], 100.0 * count[kind] / wakes, string.Join(" ", parts), chunks > 1 ? " de cada una de las " + chunks + " veces seguidas" : ""));
            }
        });
        t.Start(); t.Join(); return o.ToArray();
    }
}
'@
$kinds = [S1Cycles]::CoreKinds()
$fast = @(0..($kinds.Count - 1) | Where-Object { $kinds[$_] -eq 2 })
$slow = @(0..($kinds.Count - 1) | Where-Object { $kinds[$_] -eq 1 })
if (-not $fast.Count -or -not $slow.Count) { throw 'este procesador no es híbrido o no dice la clase de sus núcleos: esta prueba no tiene sentido aquí' }
$pinFast = $fast[[int][Math]::Floor($fast.Count / 2)]
$pinSlow = $slow[[int][Math]::Floor($slow.Count / 2)]
"fecha: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
Add-Type -AssemblyName System.Windows.Forms
$power = [System.Windows.Forms.SystemInformation]::PowerStatus
# El plan es un dato de contexto: si no se puede leer, la comprobación sigue.
$plan = try { $scheme = "$(powercfg /getactivescheme 2>$null)"; if ($LASTEXITCODE -eq 0 -and $scheme -match '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}.*$') { $Matches[0] -replace '\s+', ' ' } else { 'n/d' } } catch { 'n/d' }
'corriente: {0}; batería al {1:n0} %; plan de energía: {2}' -f $(if ($power.PowerLineStatus -eq 'Online') { 'enchufado' } else { 'sin enchufar' }), ($power.BatteryLifePercent * 100), $plan
"procesador: $((Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim()); $($kinds.Count) procesadores lógicos"
"núcleos de rendimiento ($($fast.Count)): $($fast -join ', '); de eficiencia ($($slow.Count)): $($slow -join ', ')"
'ciclos por segundo: {0:n0} millones, {1}' -f ($cyclesPerSecond / 1e6), $cyclesSource
"despertares por pasada: $Wakes; vueltas del cálculo: $WorkSize"
"el cálculo con el hilo girando sin esperas: en un núcleo de rendimiento (el $pinFast), $([S1Wake]::Spin($pinFast, $WorkSize, 300)); en uno de eficiencia (el $pinSlow), $([S1Wake]::Spin($pinSlow, $WorkSize, 300))"
# Lo anterior hace girar núcleos un par de segundos: se espera a que la
# máquina vuelva a quedarse quieta antes de la primera pasada.
Start-Sleep -Seconds 3

function Invoke-Pass([string]$label, [int]$load, [int]$chunks, [int]$pin) {
    $kids = @()
    try {
        if ($load) {
            $code = '$sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt 40) { }'
            $kids = @(1..$load | ForEach-Object { Start-Process pwsh -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile', '-Command', $code })
            Start-Sleep -Seconds 4   # el arranque de pwsh no se mide
        }
        "$(Get-Date -Format HH:mm:ss) $label"
        [S1Wake]::Run($Wakes, $WorkSize, $chunks, $pin, $kinds, $cyclesPerSecond)
        # Los procesos de carga se paran solos a los 40 s: con muchos -Wakes la pasada no cabe.
        if ($kids | Where-Object HasExited) {
            # El aviso va también por la salida normal: quien la guarde en un archivo lo ve junto a las cifras.
            '  aviso: un proceso de carga terminó antes de acabar esta pasada: sus cifras no valen'
            throw "un proceso de carga terminó antes de acabar la pasada «$label»: baja -Wakes"
        }
    } finally { foreach ($kid in $kids) { try { $kid.Kill() } catch { } } }
    if ($load) { Start-Sleep -Seconds 3 }   # que la máquina vuelva a quedarse quieta
}
Invoke-Pass 'máquina quieta' 0 1 -1
Invoke-Pass 'con 1 proceso girando' 1 1 -1
Invoke-Pass 'con 4 procesos girando' 4 1 -1
Invoke-Pass 'máquina quieta, otra vez' 0 1 -1
Invoke-Pass 'máquina quieta, el cálculo 6 veces seguidas' 0 6 -1
Invoke-Pass "máquina quieta, fijado a un núcleo de rendimiento (el $pinFast), el cálculo 6 veces seguidas" 0 6 $pinFast
Invoke-Pass "máquina quieta, fijado a un núcleo de eficiencia (el $pinSlow), el cálculo 6 veces seguidas" 0 6 $pinSlow
Invoke-Pass "con 4 procesos girando, fijado a un núcleo de rendimiento (el $pinFast), el cálculo 6 veces seguidas" 4 6 $pinFast
Invoke-Pass "con 4 procesos girando, fijado a un núcleo de eficiencia (el $pinSlow), el cálculo 6 veces seguidas" 4 6 $pinSlow
