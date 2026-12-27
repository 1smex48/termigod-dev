# Descarga el paquete NuGet oficial de Microsoft con el ConPTY empaquetable y
# deja conpty.dll y OpenConsole.exe (x64) donde el arnés los busca.
#
#   pwsh .\obtener-conpty.ps1                       # 1.24.261001001 -> vendor\conpty
#   pwsh .\obtener-conpty.ps1 -Version 1.25.261109001 -Destino vendor\conpty-1.25
#
# Comprueba el SHA-512 del paquete contra el que publica el catálogo de NuGet y
# la firma Authenticode de los dos binarios. Si algo no cuadra, no copia nada.
param(
    [string]$Version = '1.24.261001001',
    [string]$Destino = 'vendor\conpty'
)

$ErrorActionPreference = 'Stop'

# SHA-512 (base64) de cada versión, copiado del catálogo de nuget.org el 2026-11-30.
$hashes = @{
    '1.24.261001001' = 'Jj58t5UkyZtIk/6vqcl3RPttMQSjhHJDrOowbCl27on5jQvdoHdav+lKWwFSY7+tVrsVZfyUQsT1CpTgK+1U8g=='
    '1.25.261109001' = 'wA6Fbai2mUlsF2J+pmtWEoRTHiAisIGobFxJ9u4r9XFEug9JnOn0zucPLIb/ez93Jm4JUXr8pj+XAswWZpzLXg=='
}
if (-not $hashes.ContainsKey($Version)) {
    throw "No hay hash fijado para la versión $Version. Añádelo a este script tras comprobarlo en nuget.org."
}

$id = 'microsoft.windows.console.conpty'
$url = "https://api.nuget.org/v3-flatcontainer/$id/$Version/$id.$Version.nupkg"
$dest = Join-Path $PSScriptRoot $Destino
# Carpeta nueva y vacía para lo descargado: nada de aquí se ejecuta desde ella.
$work = Join-Path $PSScriptRoot "vendor\descarga-$Version"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work, $dest | Out-Null

$nupkg = Join-Path $work "$id.$Version.nupkg"
Write-Host "Descargando $url"
Invoke-WebRequest -Uri $url -OutFile $nupkg

$sha = [System.Security.Cryptography.SHA512]::Create()
$actual = [Convert]::ToBase64String($sha.ComputeHash([System.IO.File]::ReadAllBytes($nupkg)))
if ($actual -ne $hashes[$Version]) {
    throw "El SHA-512 del paquete no coincide con el del catálogo de NuGet. Descarga descartada."
}
Write-Host "SHA-512 correcto ($((Get-Item $nupkg).Length) bytes)"

# Un .nupkg es un zip.
$extract = Join-Path $work 'contenido'
[System.IO.Compression.ZipFile]::ExtractToDirectory($nupkg, $extract)

$files = @(
    Join-Path $extract 'runtimes\win-x64\native\conpty.dll'
    Join-Path $extract 'build\native\runtimes\x64\OpenConsole.exe'
)
foreach ($file in $files) {
    if (-not (Test-Path $file)) { throw "El paquete no trae $file" }
    $signature = Get-AuthenticodeSignature $file
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
        throw "Firma no válida en $(Split-Path -Leaf $file): $($signature.Status), $($signature.SignerCertificate.Subject)"
    }
    Copy-Item $file $dest -Force
    Write-Host ("{0}: versión {1}, firmado por Microsoft" -f (Split-Path -Leaf $file), (Get-Item $file).VersionInfo.FileVersion)
}
# Licencia y avisos del paquete, junto a los binarios.
Get-ChildItem $extract -File | Where-Object { $_.Name -match 'LICENSE|NOTICE|\.nuspec$' } |
    Copy-Item -Destination $dest -Force

Write-Host "Listo: $dest"
