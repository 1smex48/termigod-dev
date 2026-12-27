#Requires -Version 7.0
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    # Método de entrada que se activa: 'ja' (japonés, Microsoft IME) o 'es'
    # (teclado Español de España). Vacío: no cambia nada, solo informa.
    [ValidateSet('', 'ja', 'es')][string]$Layout = '',
    # 1 enciende el IME (el indicador pasa de «A» a «あ»); 0 lo apaga. -1: no cambia.
    [ValidateSet(-1, 0, 1)][int]$Open = -1
)
# Para la prueba del IME sin tocar la barra de tareas: activa el método de
# entrada japonés o el teclado español y dice cuál tiene la app. Equivale a
# elegirlo con Win+Espacio. El cambio vale para toda la sesión de Windows, no
# solo para la app: al acabar hay que volver a 'es'.
#
# Antes tiene que estar el japonés añadido a Windows (Configuración > Hora e
# idioma > Idioma y región). En la máquina de las pruebas, añadido por
# PowerShell, el IME no compuso (las letras salían tal cual) hasta instalar
# su «escritura básica» y añadir el teclado «Microsoft IME» en sus opciones
# de idioma; no se comprobó cuál de las dos cosas hacía falta. `-Open 1`
# enciende el IME con un mensaje de ventana; equivale a pulsar el indicador
# «A» para que pase a «あ». Da error si después Windows no dice que quedó así.
#
# Se usa la API de perfiles de entrada de Windows (Text Services Framework).
# Pedir el cambio con el mensaje WM_INPUTLANGCHANGEREQUEST solo funcionó
# mientras el japonés no tenía instalada la escritura básica.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class S1Ime {
    [ComImport, Guid("71C6E74C-0F28-11D8-A82A-00065B84435C"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IProfileMgr {
        [PreserveSig] int ActivateProfile(uint type, ushort langid, ref Guid clsid, ref Guid profile, IntPtr hkl, uint flags);
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern int GetKeyboardLayoutList(int n, [Out] IntPtr[] list);
    [DllImport("imm32.dll")] static extern IntPtr ImmGetDefaultIMEWnd(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
    // La ventana del proceso que tiene el foco, o la principal si no lo tiene ninguna.
    public static IntPtr Window(int pid, IntPtr main) {
        IntPtr fg = GetForegroundWindow(); uint owner;
        GetWindowThreadProcessId(fg, out owner);
        return owner == (uint)pid ? fg : main;
    }
    public static int Layout(IntPtr h) { uint pid; return (int)((long)GetKeyboardLayout(GetWindowThreadProcessId(h, out pid)) & 0xFFFF); }
    // WM_IME_CONTROL a la ventana del IME de la app: 5 lee si está encendido, 6 lo cambia, 1 lee el modo.
    public static long Control(IntPtr h, int cmd, long value) {
        IntPtr ime = ImmGetDefaultIMEWnd(h);
        if (ime == IntPtr.Zero) return -1;
        IntPtr result;
        if (SendMessageTimeoutW(ime, 0x0283, (IntPtr)cmd, (IntPtr)value, 2, 2000, out result) == IntPtr.Zero) return -2;
        return (long)result;
    }
    // Distribución ya cargada de ese idioma, o cero. No se carga ninguna nueva.
    static IntPtr Loaded(int langid) {
        var list = new IntPtr[32]; int n = GetKeyboardLayoutList(32, list);
        for (int i = 0; i < n; i++) if (((long)list[i] & 0xFFFF) == langid) return list[i];
        return IntPtr.Zero;
    }
    static IProfileMgr Manager() {
        return (IProfileMgr)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("33C53A50-F456-4884-B049-85FD643ECFED")));
    }
    // 0x20000000 es «para toda la sesión»; 0x4, «aunque el idioma actual sea otro».
    public static int Japanese() {
        var clsid = new Guid("03B5835F-F03C-411B-9CE2-AA23E1171E36");
        var profile = new Guid("A76C93D9-5523-4E90-AAFA-4DB112F9AC76");
        return Manager().ActivateProfile(1, 0x0411, ref clsid, ref profile, IntPtr.Zero, 0x20000004u);
    }
    public static int Spanish() {
        IntPtr hkl = Loaded(0x0C0A);
        if (hkl == IntPtr.Zero) return -1;
        var none = Guid.Empty; var none2 = Guid.Empty;
        return Manager().ActivateProfile(2, 0x0C0A, ref none, ref none2, hkl, 0x20000004u);
    }
}
'@
$main = (Get-Process -Id $ProcessId -ErrorAction Stop).MainWindowHandle
if ($main -eq [IntPtr]::Zero) { throw "el proceso $ProcessId no tiene ventana principal" }
if ($Layout) {
    $hr = if ($Layout -eq 'ja') { [S1Ime]::Japanese() } else { [S1Ime]::Spanish() }
    if ($Layout -eq 'es' -and $hr -eq -1) { throw 'Windows no tiene cargado el teclado Español (España): no hay a cuál volver' }
    if ($hr -ne 0) { throw ('Windows no activó el método de entrada {0}: 0x{1:X8}' -f $Layout, $hr) }
    # Windows contesta que sí aunque luego no cambie nada (pasó al volver a
    # español): se espera hasta tres segundos y se comprueba en la ventana.
    $wanted = if ($Layout -eq 'ja') { 0x0411 } else { 0x0C0A }
    for ($i = 0; $i -lt 10 -and [S1Ime]::Layout([S1Ime]::Window($ProcessId, $main)) -ne $wanted; $i++) { Start-Sleep -Milliseconds 300 }
    if ([S1Ime]::Layout([S1Ime]::Window($ProcessId, $main)) -ne $wanted) {
        throw "la app no pasó a '$Layout', aunque Windows aceptó la orden, que vale para toda la sesión: mira qué idioma enseña la barra de tareas. Cámbialo con Win+Espacio: tools\teclado.ps1 -ProcessId $ProcessId -Keys 'W+SPACE'"
    }
    Start-Sleep -Milliseconds 500
}
$hwnd = [S1Ime]::Window($ProcessId, $main)
if ($Open -ge 0) {
    [void][S1Ime]::Control($hwnd, 6, $Open)
    Start-Sleep -Milliseconds 300
}
$id = [S1Ime]::Layout($hwnd)
$name = switch ($id) { 0x0411 { 'japonés' } 0x0C0A { 'español' } 0x040A { 'español' } default { 'otra' } }
$state = [S1Ime]::Control($hwnd, 5, 0)
$report = 'entrada de la app: {0} (0x{1:X4}), IME encendido={2}, modo={3}' -f $name, $id, $state, [S1Ime]::Control($hwnd, 1, 0)
if ($Open -ge 0 -and $state -ne $Open) { throw "se pidió dejar el IME en $Open y no quedó así. $report" }
$report
