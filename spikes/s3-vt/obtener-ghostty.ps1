# Descarga el zip oficial de libghostty-vt para Windows x64 y deja la DLL, su
# librería de importación y las cabeceras donde `build.rs` las busca. El prototipo no está en esta copia: se conserva como referencia.
#
#   pwsh .\obtener-ghostty.ps1                 # 1.0.2 -> vendor\ghostty-vt
#
# Antes de descomprimir comprueba dos cosas, y si alguna falla no copia nada:
#   1. El SHA-256 del zip contra el fijado aquí (copiado de SHA256SUMS).
#   2. La firma minisign del zip contra la clave pública de Ghostty.
# No instala nada y no toca el PATH. Todo queda bajo vendor\, fuera de git.
param(
    [string]$Version = '1.0.2'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# SHA-256 de ghostty-vt-<versión>-x86_64-windows-gnu.zip, copiado el 2026-12-01
# de https://release.files.ghostty.org/libghostty-vt/<versión>/SHA256SUMS.
$hashes = @{
    '1.0.2' = 'f16ec4c167631e7feb24b9793d1f4b8e9b922e959c900dee984b111bb94a8fa8'
}
if (-not $hashes.ContainsKey($Version)) {
    throw "No hay hash fijado para la versión $Version. Añádelo a este script tras comprobarlo en SHA256SUMS."
}

# Clave pública minisign de Ghostty. Aparece igual en dos sitios distintos:
# https://lib.ghostty.org/vt/installing.html y PACKAGING-LIBGHOSTTY.md del
# repositorio ghostty-org/ghostty (commit 573c4a21, etiqueta vt-1.0.2).
$clave = 'RWQlAjJC23149WL2sEpT/l0QKy7hMIFhYdQOFy0Z7z7PbneUgvlsnYcV'

$nombre = "ghostty-vt-$Version-x86_64-windows-gnu"
$base = "https://release.files.ghostty.org/libghostty-vt/$Version"
$dest = Join-Path $PSScriptRoot 'vendor\ghostty-vt'
# Carpeta nueva y vacía para lo descargado: nada de aquí se ejecuta desde ella.
$work = Join-Path $PSScriptRoot "vendor\descarga-$Version"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work | Out-Null

$zip = Join-Path $work "$nombre.zip"
$firma = "$zip.minisig"
Write-Host "Descargando $base/$nombre.zip"
Invoke-WebRequest -Uri "$base/$nombre.zip" -OutFile $zip
Invoke-WebRequest -Uri "$base/$nombre.zip.minisig" -OutFile $firma

$actual = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
if ($actual -ne $hashes[$Version]) {
    throw "El SHA-256 del zip ($actual) no coincide con el fijado. Descarga descartada."
}
Write-Host "SHA-256 correcto ($((Get-Item $zip).Length) bytes)"

# La firma la comprueba un binario pequeño de este mismo prototipo, que no
# enlaza libghostty (todavía no está en vendor\).
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
cargo run --quiet --manifest-path $manifest --bin verificar-firma -- $clave $zip $firma
if ($LASTEXITCODE -ne 0) {
    throw "La firma minisign no es válida. Descarga descartada."
}

$extract = Join-Path $work 'contenido'
Expand-Archive -Path $zip -DestinationPath $extract
$origen = Join-Path $extract $nombre
foreach ($relativo in 'bin\ghostty-vt.dll', 'lib\ghostty-vt.lib', 'include\ghostty\vt.h') {
    if (-not (Test-Path (Join-Path $origen $relativo))) { throw "El zip no trae $relativo" }
}

if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
Copy-Item -Recurse $origen $dest
Set-Content -Path (Join-Path $dest 'VERSION.txt') -Encoding utf8 -Value @(
    "libghostty-vt $Version"
    "origen: $base/$nombre.zip"
    "sha256: $actual"
)

$dll = Get-Item (Join-Path $dest 'bin\ghostty-vt.dll')
Write-Host ("ghostty-vt.dll: {0} bytes" -f $dll.Length)
Write-Host "Listo: $dest"
