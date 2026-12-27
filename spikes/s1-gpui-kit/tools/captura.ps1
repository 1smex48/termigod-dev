#Requires -Version 7.0
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    [Parameter(Mandatory = $true)][string]$Out,
    # Recorte "x,y,ancho,alto" en píxeles de la captura. Vacío: toda la ventana.
    [string]$Crop = '',
    # Factor para reducir la imagen guardada (1 = tamaño real).
    [double]$Scale = 1.0,
    # Copia de la pantalla el rectángulo de la ventana en vez de pedírselo a la
    # ventana. Así salen también las ventanas que tenga encima, como la de
    # candidatos del IME. La ventana tiene que estar delante.
    [switch]$Screen
)
# Como shot.ps1, con recorte, reducción y la opción de copiar de la pantalla.
# Si la captura o el guardado fallan, el guion se para con el error: la línea
# final solo sale cuando el PNG está en disco.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Capture {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
}
'@
# Medidas en píxeles reales, también en un segundo monitor con otra escala o
# tras cambiar la escala. Se pide para el proceso y para el hilo: el modo del
# proceso solo se puede fijar una vez, y en una sesión de PowerShell otro
# guion puede haberlo fijado antes; el del hilo se puede fijar siempre.
[void][S1Capture]::SetProcessDpiAwarenessContext([IntPtr](-4))
if ([S1Capture]::SetThreadDpiAwarenessContext([IntPtr](-4)) -eq [IntPtr]::Zero) { throw 'Windows no dejó leer la ventana en píxeles reales' }
# .NET no sigue la carpeta actual de PowerShell: la ruta se resuelve aquí.
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$hwnd = (Get-Process -Id $ProcessId).MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { throw "el proceso $ProcessId no tiene ventana principal" }
$rect = New-Object S1Capture+RECT
[void][S1Capture]::GetWindowRect($hwnd, [ref]$rect)
$w = $rect.R - $rect.L; $h = $rect.B - $rect.T
if ([S1Capture]::IsIconic($hwnd)) { throw 'la ventana está minimizada: no hay nada que capturar' }
if ($w -le 0 -or $h -le 0) { throw 'la ventana no tiene tamaño' }
$src = New-Object System.Drawing.Rectangle 0, 0, $w, $h
if ($Crop) {
    $c = @($Crop -split ',' | ForEach-Object { [int]$_ })
    if ($c.Count -ne 4) { throw "recorte mal escrito: '$Crop'. Son cuatro números: x,y,ancho,alto" }
    $src = [System.Drawing.Rectangle]::Intersect($src, (New-Object System.Drawing.Rectangle $c[0], $c[1], $c[2], $c[3]))
    if ($src.Width -le 0 -or $src.Height -le 0) { throw "el recorte $Crop cae fuera de la captura, que mide ${w}x${h}" }
}
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
if ($Screen) {
    if ([S1Capture]::GetForegroundWindow() -ne $hwnd) { $g.Dispose(); $bmp.Dispose(); throw 'la ventana de la app no está delante: no se copia la pantalla' }
    $g.CopyFromScreen($rect.L, $rect.T, 0, 0, (New-Object System.Drawing.Size $w, $h))
} else {
    $hdc = $g.GetHdc()
    $ok = [S1Capture]::PrintWindow($hwnd, $hdc, 2)
    $g.ReleaseHdc($hdc)
    if (-not $ok) { $g.Dispose(); $bmp.Dispose(); throw 'la ventana no devolvió imagen (PrintWindow). Prueba con -Screen' }
}
$g.Dispose()
$ow = [Math]::Max(1, [int]($src.Width * $Scale)); $oh = [Math]::Max(1, [int]($src.Height * $Scale))
$outBmp = New-Object System.Drawing.Bitmap $ow, $oh
$og = [System.Drawing.Graphics]::FromImage($outBmp)
$og.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$og.DrawImage($bmp, (New-Object System.Drawing.Rectangle 0, 0, $ow, $oh), $src, [System.Drawing.GraphicsUnit]::Pixel)
$og.Dispose()
$outBmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$outBmp.Dispose(); $bmp.Dispose()
"captura ${w}x${h} recorte=$($src.X),$($src.Y),$($src.Width),$($src.Height) guardada ${ow}x${oh} -> $Out"
