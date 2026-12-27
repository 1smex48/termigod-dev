#Requires -Version 7.0
param(
    # Procesos dueños de las ventanas que se miden, en el orden en que se
    # alternan en cada ronda. Se mide la ventana principal de cada uno.
    [Parameter(Mandatory = $true)][int[]]$ProcessId,
    # Nombre corto de cada ventana para el registro (wt, s1...), en el mismo
    # orden. Por defecto, el nombre del proceso.
    [string[]]$Name = @(),
    # Rondas: en cada una se mide cada ventana una vez, en el orden dado.
    [int]$Rounds = 1,
    # Pulsaciones que cuentan, por ventana y ronda.
    [int]$Count = 60,
    # Pulsaciones de calentamiento antes de las que cuentan; no entran en las cifras.
    [int]$Warmup = 3,
    # Espera al azar entre pulsaciones, en milisegundos.
    [int]$MinGapMs = 250,
    [int]$MaxGapMs = 450,
    # Si el carácter no aparece (o no se borra) en este tiempo, se para.
    [int]$TimeoutMs = 1000,
    # Ancho de la zona que se vigila, en píxeles, desde el borde izquierdo de
    # lo que cambia al escribir la x. Tiene que caber dentro de una celda.
    [int]$ZoneWidth = 6,
    # Diferencia máxima por canal (0-255) para dar dos píxeles por iguales.
    [int]$Tolerance = 24,
    # Parte de los píxeles de la zona que tienen que coincidir con la imagen
    # de referencia para dar el carácter por visible (o por borrado).
    [double]$MatchFraction = 0.97,
    # Segundos sin entrada del usuario que hacen falta para empezar.
    [int]$RequireIdleSec = 300,
    # Marca de la última entrada de una ejecución anterior de esta
    # herramienta (la línea `ultima_entrada_propia=` del final). Si desde
    # entonces no ha habido más entrada, no hace falta volver a esperar.
    [uint32]$OwnTick = 0,
    # Semilla de las esperas al azar; 0 elige una y la apunta en el registro.
    [int]$Seed = 0,
    # Archivo de registro. Junto a él se guardan las imágenes de la
    # calibración. Vacío: state\medidas\latencia-<fecha>.txt.
    [string]$Out = '',
    # Deja medir con el portátil sin enchufar.
    [switch]$AllowBattery,
    # Guarda también, en la primera ronda, la ventana entera con la x
    # escrita y la zona marcada. Sale lo que se vea en ella, ruta incluida.
    [switch]$SaveWindow,
    # Apunta, para cada x, todos los sondeos: cuándo acabó cada uno y
    # cuántos píxeles vigilados seguían como antes y cuántos estaban ya como
    # con la x. Sirve para ver si hay fotogramas intermedios.
    [switch]$Trace
)
# Mide de tecla a pantalla con un método externo, igual para cualquier
# ventana: el prototipo, Windows Terminal u otro terminal.
#
# Qué mide. Para cada pulsación, el tiempo desde que se inyecta la tecla x
# con SendInput (la marca de QueryPerformanceCounter se toma justo antes de
# la llamada) hasta que vuelve el primer sondeo que ve la x en la zona
# vigilada de la imagen que compone el gestor de ventanas de Windows (DWM);
# eso es justo después de la composición con la x (deducido; ver "Cómo
# sondea"). Después borra con
# Retroceso y espera a que la zona vuelva a estar como antes; ese tiempo se
# apunta también, como dato aparte. No incluye el teclado físico (recorrido
# de la tecla, USB, controlador) ni el barrido de la pantalla: desde que DWM
# compone el fotograma hasta que el panel lo enseña pasa hasta un refresco
# más, y luego la respuesta del panel.
#
# Por qué sirve para comparar. La tecla entra por el mismo camino que la de
# un teclado, la cola de entrada de Windows, y el resultado se lee de la
# misma imagen compuesta, sin preguntar nada a la app medida. Lo que queda
# fuera, el teclado y el barrido, es igual para todas las ventanas de la
# misma pantalla (deducido), así que la diferencia entre dos ventanas medidas
# así es la de lo que sí depende de ellas: recibir la tecla, pasarla al
# shell, leer el eco, pintar y presentar.
#
# Cómo sondea. BitBlt desde el DC de la pantalla, sobre una zona pequeña. En
# esta máquina, en reposo, cada BitBlt tarda un refresco (4,17 ms a 240 Hz,
# medido el 2026-12-18). Con la ventana pintando no es tan regular: en las
# trazas del 2026-12-18 pasaron de 2,9 a 5,2 ms entre un sondeo y el
# siguiente, y el primero tras la tecla llegó a durar 11 ms. Deducido de
# eso: cada BitBlt espera a la siguiente composición de DWM, a veces a la que
# trae el fotograma nuevo de la ventana, así que sondeando sin pausa se ve
# cada fotograma compuesto y la marca de detección cae justo después de la
# composición en que aparece la x. La resolución es, por tanto, un refresco
# más o menos, la misma para todas las ventanas. Que el sondeo no retrase la
# composición de una ventana más que la de otra es una suposición. Las
# pulsaciones van a intervalos irregulares (entre -MinGapMs y -MaxGapMs) para
# que el momento de la tecla caiga al azar respecto al refresco y la mediana
# no se sesgue; también es una suposición: la espera es un Start-Sleep, de
# resolución no medida, y no se apunta en qué punto del refresco cae la tecla.
#
# Calibración, en cada ventana y ronda. Observa la ventana 1,5 s sin
# escribir y descarta los píxeles que cambian solos, como el cursor que
# parpadea. Escribe una x, la borra y compara. La zona es una franja de
# -ZoneWidth píxeles desde el borde izquierdo de lo que cambió, con la altura
# de lo que cambió en esas columnas: queda dentro de la celda de la x. Si el
# cursor parpadea, sus píxeles se descartan y la zona solo tiene la x (en
# Windows Terminal, 6x9 px); si no parpadea, entra también el cursor (en el
# prototipo, 6x23 px, la celda entera). Se vigilan solo los píxeles de la
# zona que cambiaron con la x y volvieron al borrarla, y la x cuenta como
# visible cuando casi todos (-MatchFraction, redondeado hacia arriba: con 33
# píxeles, los 33) están como en la imagen de referencia con la x ya
# escrita. Así no cuenta un fotograma intermedio, por ejemplo con el cursor
# oculto y la x todavía sin pintar, siempre que la x ocupe más de la parte
# que se perdona (en el prototipo, 29 de 138 píxeles). Antes de medir,
# comprueba que la zona no cambia sola durante 1,2 s. Guarda la zona ampliada
# antes y después de la x junto al registro. Cada pulsación apunta además
# `x_primer_cambio_ms`, el primer sondeo en que la zona ya no estaba como
# antes: si es menor que `x_ms`, hubo fotogramas intermedios (con -Trace se
# ven uno a uno y se guardan los de la primera pulsación). Un fotograma que
# solo cambie un cursor que parpadea no se ve, porque esos píxeles no se
# vigilan.
#
# Seguridad. Las teclas van a la ventana que tenga el foco, como las de un
# teclado. Por eso no empieza si ha habido entrada del usuario en los
# últimos -RequireIdleSec segundos, y antes de cada pulsación comprueba que
# la ventana medida sigue delante y en su sitio, que el ratón no se ha
# movido y que no ha habido más entrada que la suya. Si algo falla, se para
# sin enviar ninguna tecla más; puede quedar una x escrita en el terminal.
# Para traer la ventana delante puede pulsar Alt (ver Front), y el registro
# no apunta si lo hizo; tampoco apunta la ruta del ejecutable medido.
#
# Uso, desde la carpeta del prototipo y en una sesión de PowerShell 7, con
# las dos ventanas abiertas, del mismo tamaño y en la misma pantalla:
#   & .\tools\latencia-externa.ps1 -ProcessId <pid de WT>,<pid del prototipo> -Name wt,s1 -Rounds 3
# Con `pwsh -File` la lista de procesos llega como un solo texto y no vale:
# desde fuera de PowerShell, `pwsh -Command "& .\tools\latencia-externa.ps1 ..."`.
# Sin -Out, el registro va a state\medidas\. No toques el teclado ni el
# ratón mientras mide: unas tres rondas de dos ventanas tardan unos 5 minutos.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
public static class S1Lat {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }
    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)]
    struct InputUnion { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint type; public InputUnion u; }
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LASTINPUTINFO i);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool attach);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);

    // Marca (en milisegundos desde el arranque, la de GetTickCount) de la
    // última entrada de teclado o ratón, venga de quien venga. SendInput
    // también la mueve.
    public static uint LastInputTick() {
        var i = new LASTINPUTINFO();
        i.cbSize = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO));
        GetLastInputInfo(ref i);
        return i.dwTime;
    }
    public static uint Now() { return unchecked((uint)Environment.TickCount); }
    public static double IdleSeconds() { return unchecked(Now() - LastInputTick()) / 1000.0; }

    // Pulsa y suelta una tecla por código de exploración, como un teclado
    // físico, en una sola llamada a SendInput. Devuelve la marca de
    // QueryPerformanceCounter tomada justo antes de la llamada, o -1 si
    // Windows no aceptó las dos pulsaciones.
    public static long Tap(ushort scan) {
        var input = new INPUT[2];
        input[0].type = 1; input[0].u.ki.wScan = scan; input[0].u.ki.dwFlags = 0x0008u;
        input[1].type = 1; input[1].u.ki.wScan = scan; input[1].u.ki.dwFlags = 0x0008u | 0x0002u;
        int size = Marshal.SizeOf(typeof(INPUT));
        long t = Stopwatch.GetTimestamp();
        uint sent = SendInput(2, input, size);
        return sent == 2 ? t : -1;
    }

    // Trae la ventana al frente. Windows solo deja cambiar la ventana activa a
    // quien recibió la última entrada o tras un rato sin ella; si no basta con
    // unirse a la cola de entrada de la ventana activa, se envía una
    // pulsación suelta de Alt, que levanta ese bloqueo. Dice si usó el Alt.
    public static bool Front(IntPtr h, out bool usedAlt) {
        usedAlt = false;
        if (IsIconic(h)) ShowWindow(h, 9);
        for (int attempt = 0; attempt < 3; attempt++) {
            IntPtr fg = GetForegroundWindow();
            if (fg == h) return true;
            if (attempt == 2) { keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero); usedAlt = true; }
            uint pid;
            uint fgThread = GetWindowThreadProcessId(fg, out pid);
            uint me = GetCurrentThreadId();
            bool attached = fgThread != 0 && fgThread != me && AttachThreadInput(me, fgThread, true);
            BringWindowToTop(h);
            SetForegroundWindow(h);
            if (attached) AttachThreadInput(me, fgThread, false);
            System.Threading.Thread.Sleep(250);
        }
        return GetForegroundWindow() == h;
    }

    public static RECT ClientOnScreen(IntPtr h) {
        RECT c; GetClientRect(h, out c);
        POINT p = new POINT(); ClientToScreen(h, ref p);
        RECT r; r.L = p.X; r.T = p.Y; r.R = p.X + c.R; r.B = p.Y + c.B;
        return r;
    }

    // Mayor diferencia por canal entre dos píxeles BGRA.
    public static int Dist(int a, int b) {
        int d0 = Math.Abs((a & 0xFF) - (b & 0xFF));
        int d1 = Math.Abs(((a >> 8) & 0xFF) - ((b >> 8) & 0xFF));
        int d2 = Math.Abs(((a >> 16) & 0xFF) - ((b >> 16) & 0xFF));
        return Math.Max(d0, Math.Max(d1, d2));
    }

    // Marca en `mask` los píxeles de `img` que difieren de `first`.
    public static void MarkChanged(int[] first, int[] img, bool[] mask, int tol) {
        for (int i = 0; i < first.Length; i++) if (!mask[i] && Dist(first[i], img[i]) > tol) mask[i] = true;
    }

    public static int CountTrue(bool[] mask) {
        int n = 0;
        foreach (bool b in mask) if (b) n++;
        return n;
    }

    // Busca la zona. Cuenta los píxeles que cambiaron al escribir la x (de s0
    // a s1), volvieron al borrarla (s2 igual a s0) y no cambian solos
    // (blink). La zona empieza en la columna más a la izquierda de esos
    // píxeles, mide zoneW de ancho y abarca las filas contiguas (con huecos
    // de hasta 3 filas) que tienen alguno en esas columnas, empezando por la
    // fila de ese píxel. Devuelve {x, y, ancho, alto} relativo a la región, o
    // null si no cambió nada.
    public static int[] FindZone(int[] s0, int[] s1, int[] s2, bool[] blink, int w, int h, int tol, int zoneW) {
        var d = new bool[w * h];
        int xL = int.MaxValue, yL = -1;
        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) {
                int i = y * w + x;
                if (blink[i] || Dist(s0[i], s1[i]) <= tol || Dist(s0[i], s2[i]) > tol) continue;
                d[i] = true;
                if (x < xL) { xL = x; yL = y; }
            }
        }
        if (xL == int.MaxValue) return null;
        int x1 = Math.Min(w, xL + zoneW);
        var rows = new bool[h];
        for (int y = 0; y < h; y++) for (int x = xL; x < x1; x++) if (d[y * w + x]) { rows[y] = true; break; }
        int top = yL, bottom = yL, gap = 0;
        for (int y = yL - 1; y >= 0 && gap <= 3; y--) { if (rows[y]) { top = y; gap = 0; } else gap++; }
        gap = 0;
        for (int y = yL + 1; y < h && gap <= 3; y++) { if (rows[y]) { bottom = y; gap = 0; } else gap++; }
        return new int[] { xL, top, x1 - xL, bottom - top + 1 };
    }

    // Índices, dentro de la zona, de los píxeles que se vigilan: los que
    // cambiaron con la x, volvieron al borrarla y no cambian solos.
    public static int[] ProbeIndices(int[] s0, int[] s1, int[] s2, bool[] blink, int w, int[] zone, int tol) {
        var list = new List<int>();
        for (int y = 0; y < zone[3]; y++) {
            for (int x = 0; x < zone[2]; x++) {
                int i = (zone[1] + y) * w + zone[0] + x;
                if (!blink[i] && Dist(s0[i], s1[i]) > tol && Dist(s0[i], s2[i]) <= tol) list.Add(y * zone[2] + x);
            }
        }
        return list.ToArray();
    }

    // Valores de la imagen completa en los píxeles vigilados.
    public static int[] Pick(int[] img, int w, int[] zone, int[] idx) {
        var r = new int[idx.Length];
        for (int k = 0; k < idx.Length; k++) {
            int zx = idx[k] % zone[2], zy = idx[k] / zone[2];
            r[k] = img[(zone[1] + zy) * w + zone[0] + zx];
        }
        return r;
    }

    public static int[] Crop(int[] img, int w, int x, int y, int cw, int ch) {
        var r = new int[cw * ch];
        for (int j = 0; j < ch; j++) Array.Copy(img, (y + j) * w + x, r, j * cw, cw);
        return r;
    }
}

// Copia un rectángulo de la pantalla (la imagen que compone DWM) con BitBlt
// a una sección DIB de 32 bits.
public sealed class S1Grabber : IDisposable {
    [StructLayout(LayoutKind.Sequential)]
    struct BITMAPINFOHEADER {
        public uint biSize; public int biWidth; public int biHeight; public ushort biPlanes; public ushort biBitCount;
        public uint biCompression; public uint biSizeImage; public int biXPelsPerMeter; public int biYPelsPerMeter;
        public uint biClrUsed; public uint biClrImportant;
    }
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc, ref BITMAPINFOHEADER bmi, uint usage, out IntPtr bits, IntPtr section, uint offset);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
    [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, uint rop);
    [DllImport("gdi32.dll")] static extern bool GdiFlush();

    readonly IntPtr screen, mem, dib, old, bits;
    public readonly int X, Y, W, H;

    public S1Grabber(int x, int y, int w, int h) {
        X = x; Y = y; W = w; H = h;
        screen = GetDC(IntPtr.Zero);
        mem = CreateCompatibleDC(screen);
        var bmi = new BITMAPINFOHEADER();
        bmi.biSize = (uint)Marshal.SizeOf(typeof(BITMAPINFOHEADER));
        bmi.biWidth = w; bmi.biHeight = -h; bmi.biPlanes = 1; bmi.biBitCount = 32;
        IntPtr b;
        dib = CreateDIBSection(screen, ref bmi, 0, out b, IntPtr.Zero, 0);
        if (dib == IntPtr.Zero) throw new InvalidOperationException("no se pudo crear la sección DIB");
        bits = b;
        old = SelectObject(mem, dib);
    }

    // Copia la zona de la pantalla. Devuelve la marca de
    // QueryPerformanceCounter tomada al volver de BitBlt.
    public long Blt() {
        if (!BitBlt(mem, 0, 0, W, H, screen, X, Y, 0x00CC0020)) throw new InvalidOperationException("BitBlt falló");
        GdiFlush();
        return Stopwatch.GetTimestamp();
    }

    public int[] Grab() {
        Blt();
        var a = new int[W * H];
        Marshal.Copy(bits, a, 0, a.Length);
        return a;
    }

    // Cuántos de los píxeles vigilados están como en `target`.
    public int Matches(int[] idx, int[] target, int tol) {
        int n = 0;
        for (int k = 0; k < idx.Length; k++) if (S1Lat.Dist(Marshal.ReadInt32(bits, idx[k] * 4), target[k]) <= tol) n++;
        return n;
    }

    // Con Trace, cada sondeo de WaitMatch apunta su marca y cuántos píxeles
    // vigilados están como en `from` y como en `target`.
    public bool Trace;
    public readonly List<long> TraceTicks = new List<long>();
    public readonly List<int> TraceFrom = new List<int>();
    public readonly List<int> TraceTarget = new List<int>();
    public readonly List<int[]> TraceImages = new List<int[]>();

    int[] Snapshot() {
        var a = new int[W * H];
        Marshal.Copy(bits, a, 0, a.Length);
        return a;
    }

    // Sondea sin pausa hasta que al menos `need` píxeles vigilados estén como
    // en `target`. Devuelve la marca del sondeo que lo vio, o -1 si pasa
    // `timeoutTicks` desde `t0`. `prevEnd` es la marca del sondeo anterior,
    // el último que no lo vio: el cambio llegó entre las dos. `firstChange`
    // es la marca del primer sondeo en que la zona ya no estaba como en
    // `from` (el estado de partida); si coincide con la devuelta, no hubo
    // ningún fotograma intermedio.
    public long WaitMatch(int[] idx, int[] from, int[] target, int tol, int need, long t0, long timeoutTicks, out int polls, out long prevEnd, out long firstChange) {
        polls = 0;
        prevEnd = t0;
        firstChange = -1;
        TraceTicks.Clear(); TraceFrom.Clear(); TraceTarget.Clear(); TraceImages.Clear();
        while (true) {
            long end = Blt();
            polls++;
            int matchTarget = Matches(idx, target, tol);
            int matchFrom = Matches(idx, from, tol);
            if (Trace) { TraceTicks.Add(end); TraceFrom.Add(matchFrom); TraceTarget.Add(matchTarget); TraceImages.Add(Snapshot()); }
            if (firstChange < 0 && matchFrom < need) firstChange = end;
            if (matchTarget >= need) return end;
            if (end - t0 > timeoutTicks) return -1;
            prevEnd = end;
        }
    }

    public void Dispose() {
        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(IntPtr.Zero, screen);
    }
}
'@

# Píxeles reales, también con la escala de pantalla distinta de 100 %. Se pide
# para el proceso y para el hilo, como en las demás herramientas.
[void][S1Lat]::SetProcessDpiAwarenessContext([IntPtr](-4))
if ([S1Lat]::SetThreadDpiAwarenessContext([IntPtr](-4)) -eq [IntPtr]::Zero) { throw 'Windows no dejó leer la pantalla en píxeles reales' }

$tools = $PSScriptRoot
$root = Split-Path $PSScriptRoot -Parent
if (-not $Out) { $Out = Join-Path $root ("state\medidas\latencia-{0}.txt" -f (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
$base = [IO.Path]::Combine((Split-Path $Out), [IO.Path]::GetFileNameWithoutExtension($Out))
if ($MinGapMs -lt 0 -or $MaxGapMs -lt $MinGapMs) { throw 'las esperas no cuadran: hace falta 0 <= -MinGapMs <= -MaxGapMs' }
if ($Seed -eq 0) { $Seed = Get-Random -Minimum 1 -Maximum 2147483647 }
$rng = [Random]::new($Seed)
$ticksPerMs = [Diagnostics.Stopwatch]::Frequency / 1000.0
$scanX = 0x2D
$scanBack = 0x0E

# Escribe en el registro y en pantalla. Va por Write-Host para no mezclarse
# con lo que devuelven las funciones.
function Write-Log([string]$line) {
    Add-Content -LiteralPath $Out -Value $line -Encoding utf8NoBOM
    Write-Host $line
}
function Get-Stats([double[]]$values, [string]$label) {
    if ($null -eq $values -or $values.Count -eq 0) { return "${label}: sin muestras" }
    $s = @($values | Sort-Object)
    $pick = { param($f) $s[[int][Math]::Round(($s.Count - 1) * $f)] }
    "{0}: n={1} mín={2:n2} p50={3:n2} p90={4:n2} p99={5:n2} máx={6:n2} ms" -f $label, $s.Count, $s[0], (& $pick 0.5), (& $pick 0.9), (& $pick 0.99), $s[-1]
}
function Get-Median([double[]]$values) {
    $s = @($values | Sort-Object)
    $s[[int][Math]::Round(($s.Count - 1) * 0.5)]
}

# Ventanas que se miden.
$targets = @()
for ($k = 0; $k -lt $ProcessId.Count; $k++) {
    $proc = Get-Process -Id $ProcessId[$k]
    for ($i = 0; $i -lt 40 -and $proc.MainWindowHandle -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $proc.Refresh() }
    if ($proc.MainWindowHandle -eq [IntPtr]::Zero) { throw "el proceso $($ProcessId[$k]) no tiene ventana principal" }
    $label = if ($k -lt $Name.Count -and $Name[$k]) { $Name[$k] } else { $proc.ProcessName }
    $targets += [pscustomobject]@{ Name = $label; Pid = $proc.Id; Hwnd = $proc.MainWindowHandle; Process = $proc.ProcessName; Path = $proc.Path; Version = $proc.MainModule.FileVersionInfo.ProductVersion }
}

# Condición de reposo: nadie ha tocado el teclado ni el ratón en
# -RequireIdleSec segundos, o la última entrada es la de una ejecución
# anterior de esta herramienta.
$idle = [S1Lat]::IdleSeconds()
$lastTick = [S1Lat]::LastInputTick()
if ($OwnTick -ne 0 -and $lastTick -eq $OwnTick) {
    $idleNote = "sin entrada desde la última de la ejecución anterior ({0:n0} s)" -f $idle
} elseif ($idle -ge $RequireIdleSec) {
    $idleNote = "{0:n0} s sin entrada" -f $idle
} else {
    throw ("hubo entrada hace {0:n0} s y hacen falta {1} s sin entrada: no se envía nada" -f $idle, $RequireIdleSec)
}
$power = [System.Windows.Forms.SystemInformation]::PowerStatus
if ($power.PowerLineStatus -ne 'Online' -and -not $AllowBattery) { throw "el portátil no está enchufado ($($power.PowerLineStatus)): no se mide" }
$cursor0 = New-Object S1Lat+POINT
[void][S1Lat]::GetCursorPos([ref]$cursor0)
$script:known = $lastTick

Write-Log ("# latencia-externa.ps1, {0}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'))
Write-Log ("# reposo al empezar: {0}; corriente: {1}, batería {2:p0}" -f $idleNote, $power.PowerLineStatus, $power.BatteryLifePercent)
Write-Log ("# {0}" -f ((& "$tools\pantalla.ps1") -join '; '))
Write-Log ("# semilla={0} pulsaciones={1} calentamiento={2} rondas={3} espera={4}-{5} ms zona_ancho={6} tolerancia={7} coincidencia={8}" -f $Seed, $Count, $Warmup, $Rounds, $MinGapMs, $MaxGapMs, $ZoneWidth, $Tolerance, $MatchFraction)
foreach ($t in $targets) {
    $r = New-Object S1Lat+RECT
    [void][S1Lat]::GetWindowRect($t.Hwnd, [ref]$r)
    Write-Log ("# ventana {0}: proceso {1} (pid {2}, versión {3}), x={4} y={5} ancho={6} alto={7}" -f $t.Name, $t.Process, $t.Pid, $t.Version, $r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T))
}

# Comprobaciones antes de cada pulsación. Si alguna falla, se para sin
# enviar nada más.
function Assert-Safe($t, $rect0) {
    if ([S1Lat]::GetForegroundWindow() -ne $t.Hwnd) { throw "la ventana $($t.Name) ya no está delante: se para sin enviar más teclas" }
    $p = New-Object S1Lat+POINT
    [void][S1Lat]::GetCursorPos([ref]$p)
    if ($p.X -ne $cursor0.X -or $p.Y -ne $cursor0.Y) { throw 'el ratón se ha movido: se para sin enviar más teclas' }
    if ([S1Lat]::LastInputTick() -ne $script:known) { throw 'ha habido entrada que no es de esta herramienta: se para sin enviar más teclas' }
    if ($rect0) {
        $r = New-Object S1Lat+RECT
        [void][S1Lat]::GetWindowRect($t.Hwnd, [ref]$r)
        if ($r.L -ne $rect0.L -or $r.T -ne $rect0.T -or $r.R -ne $rect0.R -or $r.B -ne $rect0.B) { throw "la ventana $($t.Name) se ha movido o ha cambiado de tamaño: se para" }
    }
}
# Envía una tecla y apunta como propia la entrada que genera. Si la marca de
# última entrada no cae cerca del envío, hubo otra entrada a la vez.
function Send-Key([int]$scan) {
    $before = [S1Lat]::Now()
    $t0 = [S1Lat]::Tap([uint16]$scan)
    if ($t0 -lt 0) { throw 'Windows no aceptó la pulsación (SendInput)' }
    $t0
    $script:sentAt = $before
}
function Confirm-OwnInput {
    $tick = [S1Lat]::LastInputTick()
    $delta = [int]($tick - $script:sentAt)
    if ($delta -lt -32 -or $delta -gt 250) { throw "la última entrada ($delta ms tras la pulsación) no parece la de esta herramienta: se para" }
    $script:known = $tick
}
# Guarda píxeles BGRA como PNG, ampliados -Scale veces y con el rectángulo
# `mark` (x, y, ancho, alto, en píxeles de la imagen) marcado en rojo.
function Save-Png([int[]]$px, [int]$w, [int]$h, [int]$scale, [int[]]$mark, [string]$path) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format32bppRgb)
    $data = $bmp.LockBits((New-Object System.Drawing.Rectangle 0, 0, $w, $h), [System.Drawing.Imaging.ImageLockMode]::WriteOnly, $bmp.PixelFormat)
    try {
        for ($y = 0; $y -lt $h; $y++) { [Runtime.InteropServices.Marshal]::Copy($px, $y * $w, [IntPtr]($data.Scan0.ToInt64() + $y * $data.Stride), $w) }
    } finally { $bmp.UnlockBits($data) }
    $big = New-Object System.Drawing.Bitmap ($w * $scale), ($h * $scale)
    $g = [System.Drawing.Graphics]::FromImage($big)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
    $g.DrawImage($bmp, 0, 0, $w * $scale, $h * $scale)
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::Red), 1
    $g.DrawRectangle($pen, $mark[0] * $scale - 1, $mark[1] * $scale - 1, $mark[2] * $scale + 1, $mark[3] * $scale + 1)
    $pen.Dispose(); $g.Dispose()
    $big.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $big.Dispose(); $bmp.Dispose()
}
# Recorte alrededor de la zona, ampliado 4 veces, con la zona marcada.
function Save-Zone([int[]]$img, [int]$w, [int]$h, [int[]]$zone, [string]$path) {
    $cx = [Math]::Max(0, $zone[0] - 40); $cy = [Math]::Max(0, $zone[1] - 12)
    $cw = [Math]::Min($w - $cx, $zone[2] + 80); $ch = [Math]::Min($h - $cy, $zone[3] + 24)
    $crop = [S1Lat]::Crop($img, $w, $cx, $cy, $cw, $ch)
    Save-Png $crop $cw $ch 4 @(($zone[0] - $cx), ($zone[1] - $cy), $zone[2], $zone[3]) $path
}
function Format-Trace($probe, [long]$t0) {
    $parts = for ($k = 0; $k -lt $probe.TraceTicks.Count; $k++) {
        "{0:f1}:{1}/{2}" -f (($probe.TraceTicks[$k] - $t0) / $ticksPerMs), $probe.TraceFrom[$k], $probe.TraceTarget[$k]
    }
    $parts -join ' '
}
function Wait-Gap {
    $ms = $rng.Next($MinGapMs, $MaxGapMs + 1)
    Start-Sleep -Milliseconds $ms
    $ms
}

# Pone la ventana delante, calibra la zona y mide. Devuelve las latencias.
function Measure-Window($t, [int]$round) {
    $usedAlt = $false
    if (-not [S1Lat]::Front($t.Hwnd, [ref]$usedAlt)) { throw "Windows no dejó traer la ventana $($t.Name) al frente" }
    if ($usedAlt) { $script:known = [S1Lat]::LastInputTick() }
    # Que la ventana activa se asiente: GPUI vuelve a su ritmo de fotogramas.
    Start-Sleep -Milliseconds 1000
    $rect0 = New-Object S1Lat+RECT
    [void][S1Lat]::GetWindowRect($t.Hwnd, [ref]$rect0)
    Assert-Safe $t $rect0

    # Región: el área de cliente de la ventana, recortada a la pantalla.
    $c = [S1Lat]::ClientOnScreen($t.Hwnd)
    $vs = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $rx = [Math]::Max($c.L, $vs.Left); $ry = [Math]::Max($c.T, $vs.Top)
    $rw = [Math]::Min($c.R, $vs.Right) - $rx; $rh = [Math]::Min($c.B, $vs.Bottom) - $ry
    if ($rw -le 0 -or $rh -le 0) { throw "la ventana $($t.Name) no está en la pantalla" }
    $region = [S1Grabber]::new($rx, $ry, $rw, $rh)
    try {
        # Píxeles que cambian solos durante 1,5 s.
        $s0 = $region.Grab()
        $blink = New-Object bool[] ($rw * $rh)
        $sw = [Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt 1500) { [S1Lat]::MarkChanged($s0, $region.Grab(), $blink, $Tolerance) }
        $s0 = $region.Grab()
        Assert-Safe $t $rect0
        [void](Send-Key $scanX)
        Start-Sleep -Milliseconds 600
        Confirm-OwnInput
        $s1 = $region.Grab()
        Assert-Safe $t $rect0
        [void](Send-Key $scanBack)
        Start-Sleep -Milliseconds 600
        Confirm-OwnInput
        $s2 = $region.Grab()
        $zone = [S1Lat]::FindZone($s0, $s1, $s2, $blink, $rw, $rh, $Tolerance, $ZoneWidth)
        if ($null -eq $zone) { throw "en $($t.Name) no cambió nada al escribir la x y borrarla: ¿tiene el foco el terminal?" }
        $idx = [S1Lat]::ProbeIndices($s0, $s1, $s2, $blink, $rw, $zone, $Tolerance)
        if ($idx.Count -lt 10) { throw "en $($t.Name) la zona solo tiene $($idx.Count) píxeles que cambian con la x: no basta" }
        $before = [S1Lat]::Pick($s0, $rw, $zone, $idx)
        $after = [S1Lat]::Pick($s1, $rw, $zone, $idx)
        $tag = "{0}-r{1}" -f $t.Name, $round
        Save-Zone $s0 $rw $rh $zone "$base-$tag-antes.png"
        Save-Zone $s1 $rw $rh $zone "$base-$tag-con-x.png"
        if ($SaveWindow -and $round -eq 1) { Save-Png $s1 $rw $rh 1 $zone "$base-$($t.Name)-ventana.png" }
        $blinkCount = [S1Lat]::CountTrue($blink)
    } finally { $region.Dispose() }
    $need = [int][Math]::Ceiling($MatchFraction * $idx.Count)
    Write-Log ("# {0} ronda {1}: zona en pantalla x={2} y={3} ancho={4} alto={5}; vigila {6} píxeles, hacen falta {7}; píxeles que cambian solos en la ventana: {8}" -f $t.Name, $round, ($rx + $zone[0]), ($ry + $zone[1]), $zone[2], $zone[3], $idx.Count, $need, $blinkCount)

    # Con -Trace se copia también un margen alrededor de la zona, para
    # guardar cómo se ve cada sondeo de la primera pulsación que cuenta. Los
    # píxeles vigilados son los mismos: solo cambian sus índices.
    $px = 0; $py = 0; $pw = $zone[2]; $ph = $zone[3]
    if ($Trace) {
        $px = [Math]::Min(24, $zone[0]); $py = [Math]::Min(6, $zone[1])
        $pw = [Math]::Min($rw - $zone[0] + $px, $zone[2] + $px + 24); $ph = [Math]::Min($rh - $zone[1] + $py, $zone[3] + $py + 6)
        $idx = [int[]]@($idx | ForEach-Object { ([Math]::Floor($_ / $zone[2]) + $py) * $pw + ($_ % $zone[2]) + $px })
    }
    $probe = [S1Grabber]::new($rx + $zone[0] - $px, $ry + $zone[1] - $py, $pw, $ph)
    try {
        # La zona no puede cambiar sola.
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $frames = 0
        while ($sw.ElapsedMilliseconds -lt 1200) {
            [void]$probe.Blt(); $frames++
            if ($probe.Matches($idx, $before, $Tolerance) -lt $need) { throw "la zona de $($t.Name) cambia sin escribir nada: se para" }
        }
        $bltMs = 1200.0 / $frames
        $timeout = [long]($TimeoutMs * $ticksPerMs)
        $lat = New-Object System.Collections.Generic.List[double]
        $latBack = New-Object System.Collections.Generic.List[double]
        $probe.Trace = [bool]$Trace
        for ($i = 1 - $Warmup; $i -le $Count; $i++) {
            $gap1 = Wait-Gap
            Assert-Safe $t $rect0
            $t0 = Send-Key $scanX
            $polls = 0; $prev = 0L; $first = 0L
            $end = $probe.WaitMatch($idx, $before, $after, $Tolerance, $need, $t0, $timeout, [ref]$polls, [ref]$prev, [ref]$first)
            if ($end -lt 0) { throw "la x no apareció en $($t.Name) en $TimeoutMs ms (pulsación $i): se para" }
            Confirm-OwnInput
            $ms = ($end - $t0) / $ticksPerMs
            $msPrev = ($prev - $t0) / $ticksPerMs
            $msFirst = ($first - $t0) / $ticksPerMs
            $traceX = if ($Trace) { Format-Trace $probe $t0 } else { '' }
            if ($Trace -and $i -eq 1) {
                for ($k = 0; $k -lt $probe.TraceImages.Count; $k++) {
                    $at = ($probe.TraceTicks[$k] - $t0) / $ticksPerMs
                    Save-Png $probe.TraceImages[$k] $pw $ph 8 @($px, $py, $zone[2], $zone[3]) ("{0}-{1}-r{2}-x-sondeo{3}-{4:f0}ms.png" -f $base, $t.Name, $round, ($k + 1), $at)
                }
            }
            $gap2 = Wait-Gap
            Assert-Safe $t $rect0
            $t0b = Send-Key $scanBack
            $pollsB = 0; $prevB = 0L; $firstB = 0L
            $endB = $probe.WaitMatch($idx, $after, $before, $Tolerance, $need, $t0b, $timeout, [ref]$pollsB, [ref]$prevB, [ref]$firstB)
            if ($endB -lt 0) { throw "la x no se borró en $($t.Name) en $TimeoutMs ms (pulsación $i): se para" }
            Confirm-OwnInput
            $msB = ($endB - $t0b) / $ticksPerMs
            $kind = if ($i -le 0) { 'calentamiento' } else { 'pulsación' }
            Write-Log ("{0} {1} ronda={2} i={3} x_ms={4:f3} x_sondeo_anterior_ms={5:f3} x_primer_cambio_ms={6:f3} x_sondeos={7} retroceso_ms={8:f3} retroceso_sondeos={9} espera_antes_ms={10} espera_retroceso_ms={11}" -f $t.Name, $kind, $round, $i, $ms, $msPrev, $msFirst, $polls, $msB, $pollsB, $gap1, $gap2)
            if ($Trace) { Write-Log ("  traza x (ms:píxeles como antes/como con la x): {0}" -f $traceX) }
            if ($i -gt 0) { $lat.Add($ms); $latBack.Add($msB) }
        }
    } finally { $probe.Dispose() }
    Write-Log ("# {0} ronda {1}: un sondeo en reposo tarda {2:n2} ms de media" -f $t.Name, $round, $bltMs)
    [pscustomobject]@{ Name = $t.Name; Round = $round; X = $lat.ToArray(); Back = $latBack.ToArray() }
}

$results = @()
try {
    for ($round = 1; $round -le $Rounds; $round++) {
        foreach ($t in $targets) { $results += Measure-Window $t $round }
    }
} finally {
    Write-Log ("ultima_entrada_propia={0}" -f $script:known)
}

Write-Log '--- resumen: de tecla inyectada a fotograma compuesto con la x'
foreach ($res in $results) { Write-Log (Get-Stats $res.X ("{0} ronda {1}" -f $res.Name, $res.Round)) }
foreach ($t in $targets) {
    $all = @($results | Where-Object Name -EQ $t.Name | ForEach-Object { $_.X })
    Write-Log (Get-Stats $all ("{0} todas las rondas" -f $t.Name))
}
Write-Log '--- resumen: de Retroceso inyectado a fotograma compuesto sin la x'
foreach ($res in $results) { Write-Log (Get-Stats $res.Back ("{0} ronda {1}" -f $res.Name, $res.Round)) }
if ($targets.Count -eq 2) {
    $a = @($results | Where-Object Name -EQ $targets[0].Name | ForEach-Object { $_.X })
    $b = @($results | Where-Object Name -EQ $targets[1].Name | ForEach-Object { $_.X })
    Write-Log ("diferencia de medianas ({0} - {1}), todas las rondas: {2:n2} ms" -f $targets[1].Name, $targets[0].Name, ((Get-Median $b) - (Get-Median $a)))
}
