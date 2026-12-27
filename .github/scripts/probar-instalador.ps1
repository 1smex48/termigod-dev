# Prueba el instalador de Windows que acaba de hacer `cargo xtask installer`: lo instala, lo
# instala otra vez encima y lo desinstala, siempre en silencio, y mira lo que queda cada vez.
#
#   ./.github/scripts/probar-instalador.ps1 -Version 0.1.0-dev.5
#
# Solo en un runner de GitHub: en la máquina de alguien le quitaría la app que tuviera puesta.
# Lo llama .github/workflows/installer.yml.
#
# Falla si:
#   1. el instalador o el desinstalador no acaban bien, o tardan más de tres minutos;
#   2. en la carpeta instalada falta algo de target/dist/app, sobra algo o algo es distinto;
#   3. la app no dice la versión que se le da, o no contesta con un 0 a los avisos de Velopack;
#   4. no queda el acceso directo del menú Inicio, o es de otra app para Windows, ni la entrada en
#      las aplicaciones instaladas;
#   5. al instalar encima o al desinstalar cambian los datos del usuario;
#   6. al desinstalar queda algo de lo instalado.
# No abre la ventana de la app: el instalador, con --silent, tampoco la abre al acabar.
param([Parameter(Mandatory)][string]$Version)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'Este guion instala y desinstala Termigod: solo se lanza en un runner de GitHub.'
}

# Lo que declara xtask/src/installer.rs. Un test de xtask falla si aquí es otra cosa.
$packId = 'TermigodApp'
$title = 'Termigod'
$authors = 'Termigod'
# El que pone Velopack en el acceso directo, y con el que se presenta la app.
$appId = 'velopack.TermigodApp'

$dist = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../target/dist'))
$app = Join-Path $dist 'app'
$setup = Join-Path $dist "installer/$packId-win-Setup.exe"

$local = [Environment]::GetFolderPath('LocalApplicationData')
$root = Join-Path $local $packId
$current = Join-Path $root 'current'
$program = Join-Path $current 'termigod.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$title.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) "$title.lnk"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$packId"

# Los datos del usuario, con un archivo como el que dejaría la app.
$data = Join-Path $local 'Termigod'
$saved = Join-Path $data 'layouts/surface.json'

function Assert([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

# Lanza un programa de Velopack como lo haría el Explorador, sin tuberías: el desinstalador deja
# detrás un `cmd` que borra la carpeta, y con ellas se portaría de otra forma. Escribe en el
# registro de la ejecución lo que ha hecho.
function Invoke-Installer([string]$File, [string[]]$Arguments) {
    $log = Join-Path $env:RUNNER_TEMP "velopack-$([guid]::NewGuid()).log"
    $info = [System.Diagnostics.ProcessStartInfo]::new($File)
    $info.UseShellExecute = $true
    foreach ($argument in $Arguments + @('--silent', '--log', $log)) {
        $info.ArgumentList.Add($argument)
    }
    $process = [System.Diagnostics.Process]::Start($info)
    $finished = $process.WaitForExit(180000)
    if (-not $finished) { $process.Kill($true) }
    $text = (Test-Path $log) ? (Get-Content -Raw $log) : ''
    Write-Host $text
    Assert $finished "$File $Arguments no acaba en tres minutos."
    Assert ($process.ExitCode -eq 0) "$File $Arguments acaba con $($process.ExitCode)."
    # En silencio, un aviso que la app no contesta bien solo se ve aquí.
    Assert ($text -match 'Hook executed successfully') "$File ${Arguments}: la app no ha contestado bien."
}

# Lanza la app con la salida en tuberías: sin quien la lea, la versión saldría en una ventana.
function Invoke-App([string[]]$Arguments) {
    $info = [System.Diagnostics.ProcessStartInfo]::new($program)
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $process = [System.Diagnostics.Process]::Start($info)
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(30000)) {
        $process.Kill($true)
        throw "termigod $Arguments no acaba en 30 segundos."
    }
    Assert ($process.ExitCode -eq 0) "termigod $Arguments acaba con $($process.ExitCode): $($errors.Result)"
    $output.Result + $errors.Result
}

# Una línea por archivo, con su hash y su nombre desde la carpeta.
function Get-Contents([string]$Folder) {
    foreach ($file in Get-ChildItem -LiteralPath $Folder -Recurse -File -Force) {
        $name = [System.IO.Path]::GetRelativePath($Folder, $file.FullName)
        "$((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash) $name"
    }
}

function Assert-Installed {
    # `sq.version` lo añade Velopack: es la ficha del paquete.
    $installed = Get-Contents $current | Where-Object { $_ -notmatch ' sq\.version$' }
    $different = Compare-Object @(Get-Contents $app) @($installed)
    Assert (-not $different) "Lo instalado no es lo que se empaquetó:`n$($different | Out-String)"
    Assert (Test-Path (Join-Path $root 'Update.exe')) 'Falta Update.exe.'

    $said = (Invoke-App '--version').Trim()
    Assert ($said -ceq "Termigod $Version") "La app dice «$said» y se esperaba «Termigod $Version»."
    foreach ($hook in 'install', 'updated', 'obsolete', 'uninstall') {
        $said = Invoke-App "--veloapp-$hook", $Version
        Assert ($said -eq '') "Al aviso $hook la app contesta «$said»."
    }

    Assert (Test-Path $shortcut) 'Falta el acceso directo del menú Inicio.'
    $programs = (New-Object -ComObject Shell.Application).Namespace((Split-Path $shortcut))
    $link = $programs.ParseName((Split-Path $shortcut -Leaf))
    $identity = $link.ExtendedProperty('System.AppUserModel.ID')
    Assert ($identity -ceq $appId) "El acceso directo es de «$identity», y la app dice que es «$appId»."
    Assert (-not (Test-Path $desktop)) 'Hay un acceso directo en el escritorio.'
    $registered = Get-ItemProperty $entry
    Assert ($registered.DisplayName -ceq $title) "En las aplicaciones instaladas se llama «$($registered.DisplayName)»."
    Assert ($registered.Publisher -ceq $authors) "En las aplicaciones instaladas es de «$($registered.Publisher)»."
}

function Assert-DataUntouched {
    $files = @(Get-ChildItem -LiteralPath $data -Recurse -File -Force)
    Assert ($files.Count -eq 1 -and (Get-Content -Raw $saved) -ceq $content) 'Han cambiado los datos del usuario.'
}

foreach ($path in $root, $data, $shortcut, $entry) {
    Assert (-not (Test-Path $path)) "Ya hay algo en $path antes de empezar."
}
$null = New-Item -ItemType Directory (Split-Path $saved)
$content = [guid]::NewGuid().ToString()
# Con los nombres puestos: `-NoNewline` se queda con lo que tenga detrás.
Set-Content -LiteralPath $saved -Value $content -NoNewline

Write-Host "==> Instalar $Version"
Invoke-Installer $setup @()
Assert-Installed
Assert-DataUntouched

Write-Host '==> Instalar otra vez encima'
# Velopack borra la carpeta entera: por eso los datos no pueden estar en ella.
$leftover = Join-Path $root 'de-antes.txt'
Set-Content -LiteralPath $leftover -Value 'x'
Invoke-Installer $setup @()
Assert (-not (Test-Path $leftover)) 'Al instalar encima no se ha borrado lo de antes.'
Assert-Installed
Assert-DataUntouched

Write-Host '==> Desinstalar'
Invoke-Installer (Join-Path $root 'Update.exe') @('--uninstall')
# La carpeta la borra otro proceso unos segundos después.
$limit = [DateTime]::UtcNow.AddSeconds(60)
while ((Test-Path $root) -and [DateTime]::UtcNow -lt $limit) { Start-Sleep -Milliseconds 500 }
if (Test-Path $root) { Get-ChildItem $root -Recurse -Force | Out-String | Write-Host }
# Con el asterisco, también la que aparta al instalar encima.
$left = @(Get-ChildItem $local -Force -Filter "$packId*")
Assert ($left.Count -eq 0) "Al desinstalar queda $($left -join ', ')."
Assert (-not (Test-Path $shortcut)) 'Queda el acceso directo.'
Assert (-not (Test-Path $entry)) 'Queda la entrada en las aplicaciones instaladas.'
Assert-DataUntouched

Write-Host 'El instalador funciona: instala, instala encima y desinstala, y los datos siguen.'
