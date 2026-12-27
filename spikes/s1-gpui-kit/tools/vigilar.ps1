#Requires -Version 7.0
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # Minutos que debe cumplir la app desde que arrancó.
    [int]$Minutes = 120,
    [string]$Out = '',
    # Pide a Windows que no suspenda el equipo ni apague la pantalla mientras vigila.
    [switch]$KeepAwake
)
# Vigila la app durante la prueba de estabilidad: cada minuto apunta la
# memoria, la CPU acumulada y si la ventana responde. Solo lee. Se para
# cuando la app se cierra o cuando cumple los minutos pedidos desde su
# arranque; la última línea dice cuál de las dos cosas pasó y, si se cerró,
# con qué código de salida (0 es un cierre normal). Los minutos son de reloj:
# un salto de más de un minuto entre dos líneas indica que el equipo estuvo
# suspendido.
#
# Uso, desde la carpeta del prototipo y con la app ya abierta:
#   pwsh tools\vigilar.ps1 -ProcessId <pid> -KeepAwake
# El registro queda en state\medidas\estabilidad-memoria.txt.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Out) { $Out = Join-Path $root 'state\medidas\estabilidad-memoria.txt' }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
# `state\` no está en git: en un clon limpio la carpeta no existe.
New-Item -ItemType Directory -Force (Split-Path $Out -Parent) | Out-Null
$p = Get-Process -Id $ProcessId
$start = $p.StartTime
# Se abre ya el proceso y se conserva abierto: así Windows sigue diciendo su
# código de salida después de que se cierre, y un proceso nuevo que herede el
# mismo número no se confunde con la app.
[void]$p.SafeHandle
# PowerShell devuelve vacío, sin error, si una de esas dos lecturas falla.
if ($null -eq $start -or $null -eq $p.SafeHandle) { throw "no se pudo abrir el proceso ${ProcessId}: ¿se cerró ya?" }
if ($KeepAwake) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Awake {
    [DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint flags);
}
'@
    # ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    if ([S1Awake]::SetThreadExecutionState([uint32]2147483651) -eq 0) { Write-Warning 'Windows no aceptó mantener el equipo despierto' }
}
try {
    "--- vigilante arrancado $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); la app (pid $ProcessId) arrancó a las $($start.ToString('HH:mm:ss'))" | Add-Content $Out
    while ($true) {
        $p.Refresh()
        $now = Get-Date
        if ($p.HasExited) {
            "{0} la app ya no está en marcha (código de salida {1}); duró {2:n1} minutos" -f $now.ToString('HH:mm:ss'), $p.ExitCode, ($p.ExitTime - $start).TotalMinutes | Add-Content $Out
            break
        }
        # Un fallo pasajero al apuntar la muestra (el registro abierto un
        # momento por otro programa) no para la vigilancia: se avisa y sigue.
        try {
            '{0} privada={1:n0} MB trabajo={2:n0} MB cpu={3:n1} s responde={4}' -f $now.ToString('HH:mm:ss'), ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $p.TotalProcessorTime.TotalSeconds, $p.Responding | Add-Content $Out
        } catch { Write-Warning "$($now.ToString('HH:mm:ss')) muestra perdida: $($_.Exception.Message)" }
        if (($now - $start).TotalMinutes -ge $Minutes) {
            "{0} cumplidos {1} minutos con la app abierta" -f $now.ToString('HH:mm:ss'), $Minutes | Add-Content $Out
            break
        }
        Start-Sleep -Seconds 60
    }
} finally {
    # ES_CONTINUOUS solo: retira la petición, también si el guion se interrumpe.
    if ($KeepAwake) { [void][S1Awake]::SetThreadExecutionState([uint32]2147483648) }
}
Get-Content $Out -Tail 3
