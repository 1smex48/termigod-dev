# Lo que comparten los pasos con sesiones: agentes de mentira (`fake-agent`), un repositorio
# para ellos y cómo se crea una sesión con el teclado. Lo carga cada uno, antes de su
# `$prepare`, con `. "$PSScriptRoot/../reparto.ps1"`.
#
# Ningún agente de verdad: en el `PATH` de la app solo están los de mentira, git, PowerShell y
# Windows. El reparto va en la carpeta temporal del sistema, porque la app no usa un programa
# que esté dentro del repositorio en el que trabaja, y estas carpetas están dentro del nuestro.
$cast = Join-Path ([IO.Path]::GetTempPath()) "termigod-reparto-$PID"
$project = "$dir/proyectos/termigod" -replace '/', '\'
$gitFolder = Split-Path (Get-Command git).Source

function Git-In([string]$folder) { & "$gitFolder/git.exe" -C $folder -c user.name=p -c user.email=p@example.com -c maintenance.auto=false @args }

# Pone los agentes que se digan, cada uno con su guion: `New-Cast @{ claude = '...' }`.
function New-Cast([hashtable]$scripts) {
    $fake = Get-ChildItem "$repo/target/fake-agent/bin/*/fake-agent.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $fake) { throw 'no está `fake-agent`: lo compila cualquier test que lo use, como `cargo test -p tg-app`' }
    # Los de otras veces, si ya no los usa nadie. El de esta no se puede quitar al acabar: la app
    # se cierra después de los pasos.
    $others = Get-ChildItem ([IO.Path]::GetTempPath()) -Directory -Filter 'termigod-reparto-*' | Where-Object FullName -ne $cast
    $used = @(Get-CimInstance Win32_Process).ExecutablePath
    foreach ($other in $others) {
        if (-not ($used -like "$($other.FullName)\*")) { Remove-Item -Recurse -Force -Confirm:$false $other.FullName }
    }
    $said = @{ claude = '2.1.358 (Claude Code)'; codex = 'codex-cli 0.163.0'; opencode = '2.6.7' }
    New-Item -ItemType Directory -Force "$cast/bin" | Out-Null
    foreach ($name in $scripts.Keys) {
        New-Item -ItemType Directory -Force "$cast/$name/avisos" | Out-Null
        Copy-Item $fake "$cast/bin/$name.exe"
        [IO.File]::WriteAllText("$cast/$name/guion.txt", ($scripts[$name] -replace "`r", ''))
        [IO.File]::WriteAllText("$cast/$name/version.txt", $said[$name])
    }
    $env:TG_FAKE_AGENT_CAST = $cast
    $env:PATH = "$cast\bin", $gitFolder, (Split-Path (Get-Command pwsh).Source), "$env:SystemRoot\System32", $env:SystemRoot -join ';'
}
# Un repositorio con un commit, en `$project`.
function New-Project {
    New-Item -ItemType Directory -Force $project | Out-Null
    Git-In $project init -q -b main; 'hola' | Set-Content "$project/leeme.txt"
    Git-In $project add -A; Git-In $project commit -q -m uno
}
# Crea una sesión con el atajo. La primera pide la carpeta; las demás salen con la de antes.
function New-Session([string]$name, [string]$folder = '') {
    Keys 'S+C+n'; Wait 700; Text $name
    if ($folder) { Keys 'TAB TAB'; Text $folder }
    Wait 1600; Keys 'ENTER'; Wait 2800
}
# Lo que ha contado un agente en su arranque número `$launch`, desde 0.
function Told([string]$name, [int]$launch) { @(Get-Content "$cast/$name/avisos/$launch.txt" -ErrorAction SilentlyContinue) }
# Los programas del reparto que siguen vivos, los haya lanzado quien los haya lanzado.
function Cast-Alive { @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($cast, [StringComparison]::OrdinalIgnoreCase) }) }

