#Requires -Version 7.0
param(
    # Sin parámetros solo informa. -Hz cambia la frecuencia de la pantalla
    # principal, sin guardarla: al reiniciar vuelve la que había.
    [int]$Hz = 0,
    # Escala de la pantalla principal en tanto por ciento: 100, 125, 150, 175...
    # Esta sí se guarda: sigue puesta tras reiniciar.
    [int]$Scale = 0
)
# Lee y cambia el modo de la pantalla principal para las pruebas de S1: la
# frecuencia (medida a 60 Hz) y la escala (cambio de escala con la app
# abierta). Son ajustes del sistema: apunta los valores de antes y déjalos
# igual al terminar. Antes de cambiar nada se comprueba que la escala está en
# la lista y que Windows admite la frecuencia; después se lee cómo quedó, y
# si no es lo pedido el error dice en qué quedó. Ojo con la frecuencia: el panel de
# las pruebas admitió 77 Hz, así que una cifra mal escrita puede aplicarse.
#
# La frecuencia usa la API documentada (ChangeDisplaySettingsEx). La escala
# usa una orden de SystemParametersInfo que Microsoft no documenta: 0x009E
# devuelve, en negativo, qué puesto ocupa en la lista de escalas la que
# Windows recomienda, y 0x009F fija la escala como pasos respecto a esa. Es
# lo que hacen las herramientas públicas de cambio de escala. Si un día deja
# de funcionar, cambia la escala a mano en Configuración > Sistema > Pantalla.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Display {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public ushort dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra; public uint dmFields;
        public int dmPositionX, dmPositionY; public uint dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public ushort dmLogPixels; public uint dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
        public uint dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2, dmPanningWidth, dmPanningHeight;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool EnumDisplaySettingsW(IntPtr dev, int mode, ref DEVMODE dm);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int ChangeDisplaySettingsExW(IntPtr dev, ref DEVMODE dm, IntPtr hwnd, uint flags, IntPtr lparam);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] public static extern bool GetScaleInfo(uint action, uint param, ref int value, uint winIni);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] public static extern bool SetScaleStep(uint action, int param, IntPtr value, uint winIni);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern IntPtr MonitorFromPoint(long pt, uint flags);
    [DllImport("shcore.dll")] public static extern int GetDpiForMonitor(IntPtr mon, int type, out uint x, out uint y);
}
'@
# La escala se lee con el hilo en modo «por monitor». En otro modo Windows
# contesta con la escala que había al arrancar el proceso y un cambio no se
# ve. Se pide para el proceso y para el hilo: el modo del proceso solo se
# puede fijar una vez, y en una sesión de PowerShell otro guion puede haberlo
# fijado antes; el del hilo se puede fijar siempre.
[void][S1Display]::SetProcessDpiAwarenessContext([IntPtr](-4))
if ([S1Display]::SetThreadDpiAwarenessContext([IntPtr](-4)) -eq [IntPtr]::Zero) { throw 'Windows no dejó leer la pantalla con su escala real' }
$scales = 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500
function Get-Mode {
    $dm = New-Object S1Display+DEVMODE
    $dm.dmSize = [System.Runtime.InteropServices.Marshal]::SizeOf($dm)
    if (-not [S1Display]::EnumDisplaySettingsW([IntPtr]::Zero, -1, [ref]$dm)) { throw 'no se pudo leer el modo de pantalla' }
    $dm
}
function Get-CurrentScale {
    $x = 0; $y = 0
    if ([S1Display]::GetDpiForMonitor([S1Display]::MonitorFromPoint(0, 1), 0, [ref]$x, [ref]$y) -ne 0) { throw 'Windows no dijo la escala actual' }
    [int]($x * 100 / 96)
}
function Get-RecommendedIndex {
    $value = 0
    if (-not [S1Display]::GetScaleInfo(0x009E, 0, [ref]$value, 0)) { throw 'Windows no dijo cuál es la escala recomendada' }
    $index = - $value
    if ($index -lt 0 -or $index -ge $scales.Count) { throw "escala recomendada fuera de la lista (valor $value)" }
    $index
}
function Show-State {
    $dm = Get-Mode
    "pantalla principal: {0}x{1} a {2} Hz, escala {3} % (la recomendada es {4} %)" -f $dm.dmPelsWidth, $dm.dmPelsHeight, $dm.dmDisplayFrequency, (Get-CurrentScale), $scales[(Get-RecommendedIndex)]
}
Show-State

# Primero se comprueba todo lo pedido; hasta aquí no se ha cambiado nada.
$target = -1
if ($Scale -ne 0) {
    $target = [array]::IndexOf($scales, $Scale)
    if ($target -lt 0) { throw "escala no admitida: $Scale. Valen: $($scales -join ', ')" }
}
$mode = $null
if ($Hz -ne 0) {
    if ($Hz -lt 0) { throw "frecuencia no admitida: $Hz" }
    $mode = Get-Mode
    $mode.dmDisplayFrequency = [uint32]$Hz
    # DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY
    $mode.dmFields = 0x580000
    # CDS_TEST (2): pregunta si la pantalla admite el modo, sin cambiar nada.
    $code = [S1Display]::ChangeDisplaySettingsExW([IntPtr]::Zero, [ref]$mode, [IntPtr]::Zero, 2, [IntPtr]::Zero)
    if ($code -ne 0) { throw "la pantalla no admite $Hz Hz (código $code). No se ha cambiado nada" }
}

if ($mode) {
    # Sin CDS_UPDATEREGISTRY, el cambio no se guarda.
    $code = [S1Display]::ChangeDisplaySettingsExW([IntPtr]::Zero, [ref]$mode, [IntPtr]::Zero, 0, [IntPtr]::Zero)
    if ($code -ne 0) { throw "Windows rechazó el cambio a $Hz Hz (código $code)" }
    Start-Sleep -Seconds 3
    Show-State
    $reachedHz = (Get-Mode).dmDisplayFrequency
    if ($reachedHz -ne $Hz) { throw "la frecuencia quedó en $reachedHz Hz, no en $Hz Hz" }
}
if ($target -ge 0) {
    $step = $target - (Get-RecommendedIndex)
    # El último 1 guarda el ajuste en el perfil del usuario.
    if (-not [S1Display]::SetScaleStep(0x009F, $step, [IntPtr]::Zero, 1)) { throw "Windows rechazó la escala $Scale %" }
    # Se espera hasta 15 s a que Windows aplique el cambio.
    for ($i = 0; $i -lt 30 -and (Get-CurrentScale) -ne $Scale; $i++) { Start-Sleep -Milliseconds 500 }
    Start-Sleep -Seconds 2
    Show-State
    $reached = Get-CurrentScale
    if ($reached -ne $Scale) { throw "la escala quedó en $reached %, no en $Scale %" }
}
