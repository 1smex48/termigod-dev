#Requires -Version 7.0
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # Pasos separados por espacio. Cada paso es una tecla física, con
    # modificadores opcionales delante: S+ (Mayús), G+ (AltGr), C+ (Ctrl), A+ (Alt),
    # W+ (tecla Windows).
    # Teclas: una letra o un dígito, o el nombre de una posición del teclado
    # español: ORDINAL (º ª \), QUOTE (' ?), EXCL (¡ ¿), GRAVE (` ^ [),
    # PLUS (+ * ]), NTILDE (ñ), ACUTE (´ ¨ {), CEDILLA (ç }), LESS (< >),
    # COMMA, PERIOD, MINUS, ENTER, TAB, BACK, SPACE, ESC, UP, DOWN, LEFT, RIGHT,
    # HOME, END, DEL, PGUP, PGDN, RALT (Alt derecho), RCTRL (Ctrl derecho).
    # El IME no se enciende desde aquí: eso lo hace `ime.ps1 -Open 1`.
    # Ejemplo: 'ACUTE a S+GRAVE a G+2' escribe á, â y @. Con `*N` detrás, la
    # tecla se queda apretada y se repite N veces: 'S+C+t*25'.
    [string]$Keys = '',
    # Texto que se escribe tecla a tecla: cada carácter se convierte en las
    # teclas físicas que lo producen con la distribución Español (España).
    # Se envía después de -Keys. Un salto de línea es Intro.
    [string]$Text = '',
    [int]$DelayMs = 60
)
# Es `teclado.ps1` de `spikes/s1-gpui-kit/tools/`, con teclas apretadas y las F.
#
# Envía pulsaciones con SendInput por código de exploración (scancode), como
# las de un teclado físico: Windows las traduce con la distribución activa,
# así que pasan por las teclas muertas y por AltGr. A diferencia de
# `keys.ps1`, van a la ventana que tenga el foco: antes de cada pulsación se
# comprueba que esa ventana es la de la app, y si no lo es, se para ahí y no
# se envía nada más. La excepción son los pasos con la tecla Windows (W+),
# que solo se comprueban al empezar el paso. Los nombres de -Keys se revisan
# todos antes de enviar el primero. No sustituye a un teclado de verdad:
# prueba el camino de Windows hasta la app, no el hardware.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Keyboard {
    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)]
    struct InputUnion { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint type; public InputUnion u; }
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    // Proceso dueño de la ventana que tiene el foco.
    public static uint ForegroundPid() { uint pid; GetWindowThreadProcessId(GetForegroundWindow(), out pid); return pid; }
    public static bool Send(ushort scan, bool extended, bool up) {
        var input = new INPUT[1];
        input[0].type = 1;
        input[0].u.ki.wScan = scan;
        input[0].u.ki.dwFlags = 0x0008u | (extended ? 0x0001u : 0u) | (up ? 0x0002u : 0u);
        return SendInput(1, input, Marshal.SizeOf(typeof(INPUT))) == 1;
    }
}
'@
# Códigos de exploración del teclado ISO. Los que llevan $true son extendidos.
$scan = @{
    ORDINAL = @(0x29, $false); QUOTE = @(0x0C, $false); EXCL = @(0x0D, $false)
    GRAVE = @(0x1A, $false); PLUS = @(0x1B, $false); NTILDE = @(0x27, $false)
    ACUTE = @(0x28, $false); CEDILLA = @(0x2B, $false); LESS = @(0x56, $false)
    COMMA = @(0x33, $false); PERIOD = @(0x34, $false); MINUS = @(0x35, $false)
    ENTER = @(0x1C, $false); TAB = @(0x0F, $false); BACK = @(0x0E, $false)
    SPACE = @(0x39, $false); ESC = @(0x01, $false)
    UP = @(0x48, $true); DOWN = @(0x50, $true); LEFT = @(0x4B, $true); RIGHT = @(0x4D, $true)
    HOME = @(0x47, $true); END = @(0x4F, $true); DEL = @(0x53, $true); PGUP = @(0x49, $true); PGDN = @(0x51, $true)
    RALT = @(0x38, $true); RCTRL = @(0x1D, $true); F1 = @(0x3B, $false); F2 = @(0x3C, $false); F3 = @(0x3D, $false); F5 = @(0x3F, $false)
}
$row = @{ '1234567890' = 0x02; 'qwertyuiop' = 0x10; 'asdfghjkl' = 0x1E; 'zxcvbnm' = 0x2C }
foreach ($chars in $row.Keys) {
    for ($i = 0; $i -lt $chars.Length; $i++) { $scan[[string]$chars[$i]] = @(($row[$chars] + $i), $false) }
}
$mods = @{ S = @(0x2A, $false); C = @(0x1D, $false); G = @(0x38, $true); A = @(0x38, $false); W = @(0x5B, $true) }

# Qué teclas dan cada carácter en la distribución Español (España). El
# diccionario distingue mayúsculas; las letras y los dígitos van aparte.
$layout = New-Object 'System.Collections.Generic.Dictionary[char,string]'
foreach ($pair in @(
        @(' ', 'SPACE'), @("`n", 'ENTER'), @("`t", 'TAB'),
        @('-', 'MINUS'), @('_', 'S+MINUS'), @('.', 'PERIOD'), @(':', 'S+PERIOD'), @(',', 'COMMA'), @(';', 'S+COMMA'),
        @('!', 'S+1'), @('"', 'S+2'), @('$', 'S+4'), @('%', 'S+5'), @('&', 'S+6'), @('/', 'S+7'), @('(', 'S+8'), @(')', 'S+9'), @('=', 'S+0'),
        @("'", 'QUOTE'), @('?', 'S+QUOTE'), @('¡', 'EXCL'), @('¿', 'S+EXCL'), @('º', 'ORDINAL'), @('ª', 'S+ORDINAL'),
        @('\', 'G+ORDINAL'), @('|', 'G+1'), @('@', 'G+2'), @('#', 'G+3'), @('~', 'G+4 SPACE'), @('€', 'G+e'),
        @('+', 'PLUS'), @('*', 'S+PLUS'), @(']', 'G+PLUS'), @('[', 'G+GRAVE'), @('{', 'G+ACUTE'), @('}', 'G+CEDILLA'),
        @('<', 'LESS'), @('>', 'S+LESS'), @('ñ', 'NTILDE'), @('Ñ', 'S+NTILDE'), @('ç', 'CEDILLA'), @('Ç', 'S+CEDILLA'),
        @('á', 'ACUTE a'), @('é', 'ACUTE e'), @('í', 'ACUTE i'), @('ó', 'ACUTE o'), @('ú', 'ACUTE u'), @('ü', 'S+ACUTE u'),
        @('Á', 'ACUTE S+a'), @('É', 'ACUTE S+e'), @('Í', 'ACUTE S+i'), @('Ó', 'ACUTE S+o'), @('Ú', 'ACUTE S+u'), @('Ü', 'S+ACUTE S+u'),
        @('`', 'GRAVE SPACE'), @('^', 'S+GRAVE SPACE'), @('´', 'ACUTE SPACE'), @('¨', 'S+ACUTE SPACE')
    )) { $layout[[char]$pair[0]] = $pair[1] }

$steps = @($Keys -split '\s+' | Where-Object { $_ })
foreach ($c in $Text.ToCharArray()) {
    $s = [string]$c
    if ($s -eq "`r") { continue }
    if ($s -cmatch '^[a-z0-9]$') { $steps += $s }
    elseif ($s -cmatch '^[A-Z]$') { $steps += 'S+' + $s.ToLower() }
    elseif ($layout.ContainsKey($c)) { $steps += $layout[$c] -split ' ' }
    else { throw "carácter sin tecla conocida en la distribución española: $s" }
}
if ($steps.Count -eq 0) { throw 'no hay nada que enviar: usa -Keys o -Text' }

$hwnd = (Get-Process -Id $ProcessId).MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { throw "el proceso $ProcessId no tiene ventana principal" }

# Se resuelven todos los pasos antes de enviar el primero: un nombre mal
# escrito no deja la secuencia a medias.
$plan = @(foreach ($step in $steps) {
        $times = 1; if ($step -match "^(.+)\*(\d+)$") { $step = $Matches[1]; $times = [int]$Matches[2] }; $parts = $step -split "\+"
        $key = $scan[$parts[-1]]
        if (-not $key) { throw "tecla desconocida: $step. No se ha enviado nada" }
        $held = @()
        if ($parts.Count -gt 1) {
            foreach ($m in $parts[0..($parts.Count - 2)]) {
                if (-not $mods.ContainsKey($m)) { throw "modificador desconocido: $step. No se ha enviado nada" }
                $held += , $mods[$m]
            }
        }
        [pscustomobject]@{ Times = $times; Key = $key; Held = $held; System = ($held.Count -gt 0 -and $parts[0..($parts.Count - 2)] -contains 'W') }
    })

function Send-Key($code, [bool]$up) { [S1Keyboard]::Send([uint16]$code[0], [bool]$code[1], $up) }
$sent = 0
foreach ($item in $plan) {
    # Teclas de este paso que se han llegado a pulsar: al final se sueltan
    # esas y solo esas, pase lo que pase.
    $pressed = [System.Collections.Generic.List[object]]::new()
    $gap = if ($item.System) { 60 } else { [int]($DelayMs / 3) }
    try {
        $first = $true
        foreach ($code in $item.Held + , $item.Key) {
            # Con la tecla Windows el foco pasa a Windows a mitad del paso
            # (Win+Espacio abre el selector de idioma): la ventana se
            # comprueba solo antes de empezar.
            if (($first -or -not $item.System) -and [S1Keyboard]::ForegroundPid() -ne $ProcessId) {
                throw "la ventana de la app no tiene el foco: se para aquí, con $sent pasos enviados de $($plan.Count)"
            }
            $first = $false
            # Se apunta antes de pulsar: si el guion se corta entre las dos
            # líneas, se suelta una tecla que no estaba pulsada, que no hace
            # nada; al revés quedaría pulsada.
            $pressed.Add($code)
            if (-not (Send-Key $code $false)) { throw "Windows no aceptó la tecla (SendInput): se para aquí, con $sent pasos enviados de $($plan.Count)" }
            Start-Sleep -Milliseconds $gap
        }
        for ($n = 1; $n -lt $item.Times; $n++) { if ([S1Keyboard]::ForegroundPid() -ne $ProcessId) { throw "sin foco al repetir" }; [void](Send-Key $item.Key $false); Start-Sleep -Milliseconds 33 }
        if ($item.System) { Start-Sleep -Milliseconds 60 }
    } finally {
        for ($i = $pressed.Count - 1; $i -ge 0; $i--) {
            if (-not (Send-Key $pressed[$i] $true)) { Write-Warning ('Windows no aceptó soltar la tecla de código 0x{0:X2}: puede haber quedado pulsada' -f $pressed[$i][0]) }
            if ($i -eq $pressed.Count - 1) { Start-Sleep -Milliseconds $gap }
        }
    }
    $sent++
    Start-Sleep -Milliseconds $DelayMs
}
"enviadas $sent teclas"
