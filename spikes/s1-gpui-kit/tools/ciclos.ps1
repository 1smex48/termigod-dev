#Requires -Version 7.0
# Contador de ciclos de procesador, para medir la CPU de la app. Lo cargan
# measure.ps1, reposo.ps1, comprobar-ciclos.ps1 y comprobar-despertar.ps1 con
# `. "$PSScriptRoot\ciclos.ps1"`; solo no hace nada.
#
# Windows ofrece dos contadores de CPU y no valen lo mismo:
#
#   - El de tiempos (`TotalProcessorTime`). No mide: cada 15,6 ms carga ese
#     paso entero al hilo que encuentra ejecutándose. Los hilos de GPUI se
#     despiertan en reposo en cada refresco de pantalla y trabajan unos
#     microsegundos. Según caigan los pasos, una medida de este contador puede
#     dar cero durante minutos o varias veces el consumo real. En medias de
#     muchos minutos se acerca más; cuánto, no se ha comprobado.
#   - El de ciclos (`QueryProcessCycleTime`, `QueryThreadCycleTime`). Cuenta,
#     sin muestrear, el tiempo que cada hilo ocupa un núcleo, también dentro
#     de Windows. Es el que vale.
#
# Ojo con lo que mide el de ciclos. No cuenta ciclos reales del núcleo: cuenta
# pasos de un reloj del procesador (el TSC) que en este equipo va a ritmo
# fijo, 3.072 MHz, vaya el núcleo rápido o lento y sea de rendimiento o de
# eficiencia. Mide tiempo de núcleo, no trabajo hecho: el mismo trabajo cuesta
# más «ciclos» en un núcleo lento. Por eso se puede pasar a tiempo dividiendo
# por una constante, `$cyclesPerSecond`, y por eso el script se niega a medir
# si el procesador no declara que ese reloj va a ritmo fijo.
#
# `$cyclesPerSecond` es la frecuencia de ese reloj. Se toma del propio
# procesador (CPUID, hoja 15h) si la da y cuadra con la medida; si no, se
# queda la medida, que sale algo corta (ver CyclesPerSecond). `$cyclesSource`
# dice de dónde salió. Cargar esto tarda un segundo.
if (-not ('S1Cycles' -as [type])) {
    Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Runtime.Intrinsics.X86;
using System.Threading;
public static class S1Cycles {
    [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentThread();
    [DllImport("kernel32.dll")] static extern uint GetCurrentProcessorNumber();
    [DllImport("kernel32.dll")] static extern UIntPtr SetThreadAffinityMask(IntPtr h, UIntPtr mask);
    [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr h, out ulong cycles);
    [DllImport("kernel32.dll")] static extern bool QueryProcessCycleTime(IntPtr h, out ulong cycles);
    // Ciclos gastados por todos los hilos de un proceso, vivos o ya
    // terminados. `handle` es el de System.Diagnostics.Process. -1 si no se
    // pueden leer.
    public static double ProcessCycles(IntPtr handle) {
        ulong c; return QueryProcessCycleTime(handle, out c) ? (double)c : -1;
    }
    // Ciclos gastados por un hilo de cualquier proceso desde que nació; -1 si
    // el hilo ya no existe o no se puede abrir.
    public static double ThreadCycles(uint id) {
        IntPtr h = OpenThread(0x0800, false, id);
        if (h == IntPtr.Zero) return -1;
        try { ulong c; return QueryThreadCycleTime(h, out c) ? (double)c : -1; } finally { CloseHandle(h); }
    }
    // Ciclos por segundo medidos: los que Windows le cuenta a este hilo
    // mientras da vueltas sin parar. Sale siempre algo de menos, porque al
    // hilo no se le cuentan las interrupciones ni los ratos en que lo
    // desalojan: entre un 0,1 y un 0,7 % con la máquina quieta y hasta un
    // 3,5 % con otros programas trabajando. Se queda con la mejor de cinco
    // pasadas de `ms` milisegundos.
    public static double CyclesPerSecond(int ms) {
        double best = 0;
        for (int i = 0; i < 5; i++) {
            ulong c0, c1;
            QueryThreadCycleTime(GetCurrentThread(), out c0); long t0 = Stopwatch.GetTimestamp();
            long end = t0 + Stopwatch.Frequency * ms / 1000;
            while (Stopwatch.GetTimestamp() < end) { }
            QueryThreadCycleTime(GetCurrentThread(), out c1); long t1 = Stopwatch.GetTimestamp();
            double rate = (c1 - c0) / ((t1 - t0) / (double)Stopwatch.Frequency);
            if (rate > best) best = rate;
        }
        return best;
    }
    // true si el procesador declara que su reloj de ciclos va a ritmo fijo
    // (CPUID 80000007h, bit 8 de EDX).
    public static bool ClockIsInvariant() {
        if (!X86Base.IsSupported) return false;
        if ((uint)X86Base.CpuId(unchecked((int)0x80000000), 0).Eax < 0x80000007u) return false;
        return (X86Base.CpuId(unchecked((int)0x80000007), 0).Edx & 0x100) != 0;
    }
    // Frecuencia del reloj de ciclos según el propio procesador (CPUID 15h:
    // cristal por multiplicador), en ciclos por segundo; 0 si no la da.
    public static double ClockHz() {
        if (!X86Base.IsSupported || (uint)X86Base.CpuId(0, 0).Eax < 0x15) return 0;
        var leaf = X86Base.CpuId(0x15, 0);
        if (leaf.Eax == 0 || leaf.Ebx == 0 || leaf.Ecx == 0) return 0;
        return (double)(uint)leaf.Ecx * (uint)leaf.Ebx / (uint)leaf.Eax;
    }
    // Clase de cada procesador lógico en un procesador híbrido (CPUID 1Ah,
    // leído con el hilo fijado a cada uno): 2 = núcleo de rendimiento,
    // 1 = núcleo de eficiencia, 0 = no se sabe o el procesador no es híbrido.
    public static int[] CoreKinds() {
        int n = Environment.ProcessorCount; var kinds = new int[n];
        if (!X86Base.IsSupported || n > 64 || (uint)X86Base.CpuId(0, 0).Eax < 0x1A) return kinds;
        // En un hilo aparte, para no dejar fijado el de PowerShell.
        var t = new Thread(() => {
            for (int cpu = 0; cpu < n; cpu++) {
                if (SetThreadAffinityMask(GetCurrentThread(), (UIntPtr)(1UL << cpu)) == UIntPtr.Zero) continue;
                Thread.Sleep(1);
                if (GetCurrentProcessorNumber() != (uint)cpu) continue;
                uint kind = (uint)X86Base.CpuId(0x1A, 0).Eax >> 24;
                kinds[cpu] = kind == 0x40 ? 2 : kind == 0x20 ? 1 : 0;
            }
        });
        t.Start(); t.Join(); return kinds;
    }
}
'@
}
if (-not [S1Cycles]::ClockIsInvariant()) { throw 'el reloj de ciclos de este procesador no va a ritmo fijo: los ciclos no se pueden pasar a tiempo' }
$cyclesMeasured = [S1Cycles]::CyclesPerSecond(200)
if ($cyclesMeasured -le 0) { throw 'no se pudo medir cuántos ciclos por segundo cuenta este procesador' }
$cyclesPerSecond = [S1Cycles]::ClockHz()
# El dato del procesador solo se acepta si la medida lo confirma: nunca queda
# por encima de él y, salvo con la máquina muy cargada, tampoco un 5 % por debajo.
if ($cyclesPerSecond -gt 0 -and $cyclesMeasured -le $cyclesPerSecond * 1.005 -and $cyclesMeasured -ge $cyclesPerSecond * 0.95) {
    $cyclesSource = 'según el procesador (CPUID 15h); medidos con un bucle, {0:n0} millones' -f ($cyclesMeasured / 1e6)
} else {
    $cyclesPerSecond = $cyclesMeasured
    $cyclesSource = 'medidos con un bucle; el procesador no da la cifra o no cuadra con la medida'
}
