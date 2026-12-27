#Requires -Version 7.0
# Ratón inyectado dentro de la ventana de la app. Comprueba lo mismo que `ventana.ps1`: que
# está delante y que en el punto no hay otra ventana. Las acciones, separadas por espacios:
#   m:X,Y mover   d pulsar   u soltar   c clic   cc dos   ccc tres   r:N rueda (N muescas,
#   negativo hacia abajo)   w:MS esperar   o:X,Y mover aunque quede fuera (con un botón
#   pulsado)   S+ C+ A+ - pulsar Mayús, Ctrl o Alt / soltarlos todos   p forma del puntero
#   R:N rueda en unidades sueltas (120 es una muesca)
param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][string]$Do)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Raton {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct U { [FieldOffset(0)] public MI mi; [FieldOffset(0)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] struct IN { public uint type; public U u; }
  [StructLayout(LayoutKind.Sequential)] struct CI { public int size, flags; public IntPtr cursor; public POINT p; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, IN[] i, int s);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CI c);
  [DllImport("user32.dll")] static extern IntPtr LoadCursorW(IntPtr h, IntPtr n);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  public static uint PidAt(int x, int y) { POINT p; p.X = x; p.Y = y; uint pid; GetWindowThreadProcessId(WindowFromPoint(p), out pid); return pid; }
  public static void Mouse(uint flags, int data) { var i = new IN[1]; i[0].u.mi.flags = flags; i[0].u.mi.data = unchecked((uint)data); if (SendInput(1, i, Marshal.SizeOf(typeof(IN))) != 1) throw new Exception("SendInput"); }
  public static void Key(ushort scan, bool up) { var i = new IN[1]; i[0].type = 1; i[0].u.ki.scan = scan; i[0].u.ki.flags = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static bool At(int x, int y) { POINT p; return GetCursorPos(out p) && p.X == x && p.Y == y; }
  public static string Shape() { var c = new CI(); c.size = Marshal.SizeOf(typeof(CI)); GetCursorInfo(ref c); if (c.flags == 0) return "escondido";
    foreach (var n in new[] { "flecha:32512", "texto:32513", "mano:32649", "horizontal:32644", "vertical:32645" }) { var s = n.Split(':'); if (LoadCursorW(IntPtr.Zero, (IntPtr)int.Parse(s[1])) == c.cursor) return s[0]; } return "otro"; }
}
'@
[void][Raton]::SetThreadDpiAwarenessContext([IntPtr](-4))
$h = (Get-Process -Id $ProcessId).MainWindowHandle
$mods = @{ 'S+' = 0x2A; 'C+' = 0x1D; 'A+' = 0x38 }
$held = @(); $down = $false
function Check { if ([Raton]::GetForegroundWindow() -ne $h) { throw 'la ventana no está delante' } }
function Go([string]$at, [bool]$outside) {
    Check
    $r = New-Object Raton+RECT; [void][Raton]::GetWindowRect($h, [ref]$r)
    $x, $y = $at.Split(',') | ForEach-Object { [int]$_ }; $x += $r.L; $y += $r.T
    if (-not $outside -and [Raton]::PidAt($x, $y) -ne $ProcessId) { throw "en $at no está la app" }
    if ($outside -and -not $down) { throw 'solo se sale con un botón pulsado' }
    [void][Raton]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 40
    if (-not [Raton]::At($x, $y)) { throw 'el cursor se ha movido solo' }
}
try {
    foreach ($step in $Do.Split(' ', [StringSplitOptions]::RemoveEmptyEntries)) {
        $name, $arg = $step.Split(':', 2)
        switch -CaseSensitive ($name) {
            'm' { Go $arg $false }
            'o' { Go $arg $true }
            'w' { Start-Sleep -Milliseconds ([int]$arg) }
            'd' { Check; [Raton]::Mouse(2, 0); $down = $true; Start-Sleep -Milliseconds 40 }
            'u' { [Raton]::Mouse(4, 0); $down = $false; Start-Sleep -Milliseconds 40 }
            { $_ -cmatch '^c+$' } { Check; foreach ($_ in 1..$name.Length) { [Raton]::Mouse(2, 0); Start-Sleep -Milliseconds 25; [Raton]::Mouse(4, 0); Start-Sleep -Milliseconds 45 } }
            'r' { Check; $n = [int]$arg; foreach ($_ in 1..[math]::Abs($n)) { [Raton]::Mouse(0x800, 120 * [math]::Sign($n)); Start-Sleep -Milliseconds 20 } }
            'R' { Check; [Raton]::Mouse(0x800, [int]$arg); Start-Sleep -Milliseconds 20 }
            'p' { [Raton]::Shape() }
            # Una captura con lo que esté pulsado. `Shot` es del guion que llama.
            's' { Shot $arg }
            '-' { foreach ($k in $held) { [Raton]::Key($k, $true) }; $held = @() }
            default { if (-not $mods.ContainsKey($name)) { throw "paso raro: $step" }; Check; [Raton]::Key($mods[$name], $false); $held += $mods[$name] }
        }
    }
} finally {
    if ($down) { [Raton]::Mouse(4, 0) }
    foreach ($k in $held) { [Raton]::Key($k, $true) }
}
