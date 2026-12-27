# Lo que gasta la barra con una sesión en «trabajando» que no escribe nada (criterio 7 del hito
# 2): como mucho 2 renders por segundo con la ventana delante y 0 sin el foco. Y la CPU, con el
# contador de ciclos. `fake-agent` vive 120 s, así que son cuatro ventanas de 10 s cada vez.
. "$PSScriptRoot/../reparto.ps1"
. "$tools/ciclos.ps1"
$prepare = { New-Project; New-Cast @{ claude = "osc7501 state=working`nremember`nhang`n" } }
function Measure-Working([string]$what, [double]$most) {
    Wait 6000
    $seen = foreach ($_ in 1..4) {
        $before = Renders; $cycles = [S1Cycles]::ProcessCycles($app.Handle); $watch = [Diagnostics.Stopwatch]::StartNew()
        Wait 10000
        $spent = ([S1Cycles]::ProcessCycles($app.Handle) - $cycles) / $cyclesPerSecond / $watch.Elapsed.TotalSeconds * 100
        [pscustomobject]@{ renders = (Renders) - $before; cpu = $spent }
    }
    Check "$what, como mucho $most renders en 10 s" (-not ($seen | Where-Object renders -gt $most)) ($seen.renders -join ' ')
    '    CPU: {0} % de un núcleo' -f (($seen.cpu | ForEach-Object { '{0:n2}' -f $_ }) -join ' ')
}
$test = {
    New-Session 'Una que trabaja' $project; Shot 'trabajando'
    Measure-Working 'trabajando, con la ventana delante' 21
    Check 'sigue trabajando' ((Cast-Alive).Count -eq 1)
    Blur; Measure-Working 'trabajando, sin el foco' 0
    Check 'sigue trabajando' ((Cast-Alive).Count -eq 1)
    # Con una trabajando, la primera X pregunta; la segunda, que da `guion.ps1`, cierra.
    Front; Wait 300; [void]$app.CloseMainWindow(); Wait 1800; Shot 'pregunta'
    Check 'la primera X no cierra' (-not $app.HasExited)
}
