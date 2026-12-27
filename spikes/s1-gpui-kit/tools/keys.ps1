param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # Teclas separadas por espacio: letras/dígitos sueltos o nombres (ENTER, TAB, BACK, SPACE, UP, DOWN, LEFT, RIGHT, ESC).
    [Parameter(Mandatory = $true)][string]$Keys,
    [int]$Repeat = 1,
    [int]$DelayMs = 100
)
# Envía pulsaciones a la ventana principal del proceso con PostMessage
# (WM_KEYDOWN + WM_KEYUP). Van directas a esa ventana: no cambian el foco ni
# llegan a ninguna otra aplicación. El bucle de mensajes de GPUI las trata
# igual que las del teclado (TranslateMessage genera el WM_CHAR).
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Keys {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint code, uint mapType);
    public static void Tap(IntPtr h, uint vk) {
        uint scan = MapVirtualKeyW(vk, 0);
        long down = 1 | ((long)scan << 16);
        long up = down | (1L << 30) | (1L << 31);
        PostMessageW(h, 0x0100, (IntPtr)vk, (IntPtr)down);
        PostMessageW(h, 0x0101, (IntPtr)vk, (IntPtr)up);
    }
}
'@
$names = @{ ENTER = 0x0D; TAB = 0x09; BACK = 0x08; SPACE = 0x20; ESC = 0x1B; LEFT = 0x25; UP = 0x26; RIGHT = 0x27; DOWN = 0x28 }
$hwnd = (Get-Process -Id $ProcessId -ErrorAction Stop).MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { throw "el proceso $ProcessId no tiene ventana principal" }
$list = $Keys -split '\s+' | Where-Object { $_ }
$sent = 0
for ($r = 0; $r -lt $Repeat; $r++) {
    foreach ($k in $list) {
        $vk = if ($names.ContainsKey($k.ToUpper())) { $names[$k.ToUpper()] } else { [int][char]($k.ToUpper()[0]) }
        [S1Keys]::Tap($hwnd, [uint32]$vk)
        $sent++
        Start-Sleep -Milliseconds $DelayMs
    }
}
"enviadas $sent teclas"
