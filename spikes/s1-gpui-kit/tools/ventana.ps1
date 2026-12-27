#Requires -Version 7.0
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # info: dice dónde está la ventana. front: la trae al frente.
    # size: la deja en -Width x -Height píxeles. maximize / restore.
    # click: clic izquierdo en -X, -Y (píxeles desde la esquina de la ventana).
    # drag: arrastra de -X, -Y a -ToX, -ToY. close: pide el cierre como la X.
    [Parameter(Mandatory = $true)][ValidateSet('info', 'front', 'size', 'maximize', 'restore', 'click', 'drag', 'close')][string]$Action,
    [int]$Width = 0,
    [int]$Height = 0,
    [int]$X = 0,
    [int]$Y = 0,
    [int]$ToX = 0,
    [int]$ToY = 0
)
# Maneja la ventana principal de la app desde fuera, para las pruebas que
# antes pedían manos: traerla al frente, cambiarle el tamaño, hacer clic o
# arrastrar dentro de ella y cerrarla.
#
# El clic y el arrastre mueven el ratón de verdad (SendInput). Solo se hacen
# si la ventana de la app está delante, el punto cae dentro de ella y lo que
# hay en ese punto de la pantalla es de la app, no una ventana de otro
# programa que la tape.
#
# `front` le quita el foco a la ventana que lo tenga. Si Windows no lo permite
# a la primera, envía una pulsación suelta de Alt, que recibe esa otra
# ventana: es la forma conocida de levantar el bloqueo.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Window {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint type; public MOUSEINPUT mi; }
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    // Windows solo deja cambiar la ventana activa a quien ya recibe la entrada.
    // Primero se prueba uniéndose a la cola de entrada de la ventana activa;
    // si no basta, con una pulsación suelta de Alt, que levanta ese bloqueo.
    public static bool Front(IntPtr h) {
        if (IsIconic(h)) ShowWindow(h, 9);
        for (int attempt = 0; attempt < 2; attempt++) {
            IntPtr fg = GetForegroundWindow();
            if (fg == h) return true;
            if (attempt == 1) { keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero); }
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
    // Pulsa o suelta el botón izquierdo donde esté el cursor. Dice si Windows lo aceptó.
    public static bool Button(bool down) {
        var input = new INPUT[1];
        input[0].type = 0;
        input[0].mi.dwFlags = down ? 0x0002u : 0x0004u;
        return SendInput(1, input, Marshal.SizeOf(typeof(INPUT))) == 1;
    }
    // Dice si el cursor está exactamente en ese punto de la pantalla.
    public static bool CursorAt(int x, int y) { POINT p; return GetCursorPos(out p) && p.X == x && p.Y == y; }
    // Proceso dueño de la ventana que hay en ese punto de la pantalla; cero si no hay ninguna.
    public static uint PidAt(int x, int y) {
        POINT p; p.X = x; p.Y = y;
        IntPtr h = WindowFromPoint(p);
        if (h == IntPtr.Zero) return 0;
        uint pid; GetWindowThreadProcessId(h, out pid); return pid;
    }
}
'@
# Medidas en píxeles reales, también en un segundo monitor con otra escala o
# tras cambiar la escala. Se pide para el proceso y para el hilo: el modo del
# proceso solo se puede fijar una vez, y en una sesión de PowerShell otro
# guion puede haberlo fijado antes; el del hilo se puede fijar siempre.
[void][S1Window]::SetProcessDpiAwarenessContext([IntPtr](-4))
if ([S1Window]::SetThreadDpiAwarenessContext([IntPtr](-4)) -eq [IntPtr]::Zero) { throw 'Windows no dejó leer la ventana en píxeles reales' }
$proc = Get-Process -Id $ProcessId
# La ventana tarda un momento en existir tras arrancar el proceso.
for ($i = 0; $i -lt 40 -and $proc.MainWindowHandle -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $proc.Refresh() }
$hwnd = $proc.MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { throw "el proceso $ProcessId no tiene ventana principal" }
function Get-Rect { $r = New-Object S1Window+RECT; [void][S1Window]::GetWindowRect($hwnd, [ref]$r); $r }
function Assert-Inside($r, $px, $py) {
    if ([S1Window]::GetForegroundWindow() -ne $hwnd) { throw 'la ventana de la app no está delante: no se mueve el ratón' }
    if ($px -lt 0 -or $py -lt 0 -or $px -ge ($r.R - $r.L) -or $py -ge ($r.B - $r.T)) { throw "el punto $px,$py cae fuera de la ventana" }
    $owner = [S1Window]::PidAt($r.L + $px, $r.T + $py)
    if ($owner -ne $ProcessId) { throw "en el punto $px,$py hay una ventana de otro proceso (pid $owner): no se mueve el ratón" }
}
function Send-ButtonDown { if (-not [S1Window]::Button($true)) { throw 'Windows no aceptó el botón del ratón (SendInput)' } }
function Send-ButtonUp { if (-not [S1Window]::Button($false)) { Write-Warning 'Windows no aceptó soltar el botón del ratón: puede haber quedado pulsado' } }
# Lleva el cursor al punto y comprueba, justo antes de pulsar, que sigue ahí:
# si alguien mueve el ratón en ese momento, no se hace clic en otro sitio.
function Move-Cursor($sx, $sy, [int]$waitMs) {
    if (-not [S1Window]::SetCursorPos($sx, $sy)) { throw 'Windows no dejó mover el cursor' }
    Start-Sleep -Milliseconds $waitMs
    if (-not [S1Window]::CursorAt($sx, $sy)) { throw 'el cursor ya no está donde se dejó: no se pulsa el botón' }
}
switch ($Action) {
    'info' { }
    'front' { if (-not [S1Window]::Front($hwnd)) { throw 'Windows no dejó traer la ventana al frente' } }
    'size' {
        if ($Width -le 0 -or $Height -le 0) { throw 'size necesita -Width y -Height' }
        if ([S1Window]::IsZoomed($hwnd)) { [void][S1Window]::ShowWindow($hwnd, 9) }
        $r = Get-Rect
        # SWP_NOZORDER | SWP_NOACTIVATE
        [void][S1Window]::SetWindowPos($hwnd, [IntPtr]::Zero, $r.L, $r.T, $Width, $Height, 0x0014)
    }
    'maximize' { [void][S1Window]::ShowWindow($hwnd, 3) }
    'restore' { [void][S1Window]::ShowWindow($hwnd, 9) }
    'click' {
        $r = Get-Rect; Assert-Inside $r $X $Y
        Move-Cursor ($r.L + $X) ($r.T + $Y) 80
        # Pase lo que pase, se pide soltar el botón.
        try { Send-ButtonDown; Start-Sleep -Milliseconds 60 } finally { Send-ButtonUp }
    }
    'drag' {
        $r = Get-Rect; Assert-Inside $r $X $Y; Assert-Inside $r $ToX $ToY
        Move-Cursor ($r.L + $X) ($r.T + $Y) 120
        try {
            Send-ButtonDown; Start-Sleep -Milliseconds 120
            for ($i = 1; $i -le 12; $i++) {
                [void][S1Window]::SetCursorPos($r.L + $X + [int](($ToX - $X) * $i / 12), $r.T + $Y + [int](($ToY - $Y) * $i / 12))
                Start-Sleep -Milliseconds 40
            }
            Start-Sleep -Milliseconds 300
        } finally { Send-ButtonUp }
    }
    'close' { [void][S1Window]::PostMessageW($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
}
Start-Sleep -Milliseconds 150
$r = Get-Rect
"ventana x={0} y={1} ancho={2} alto={3} maximizada={4} delante={5}" -f $r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T), [S1Window]::IsZoomed($hwnd), ([S1Window]::GetForegroundWindow() -eq $hwnd)
