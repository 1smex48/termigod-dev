# El reposo, como lo pide `docs/identidad-visual.md` («Movimiento y reposo»): tras 20 s con la
# app quieta, ocho ventanas de 10 s sin ningún render. Dos veces: con el foco en un terminal
# y sin él. Tarda unos cuatro minutos. Hay que dejar la máquina quieta.
function Measure-Rest([string]$what) {
    Wait 20000
    $seen = foreach ($_ in 1..8) { $before = Renders; Wait 10000; (Renders) - $before }
    Check "en reposo $what, renders en ocho ventanas de 10 s" (($seen | Measure-Object -Sum).Sum -eq 0) ($seen -join ' ')
}
$test = {
    Text "clear`n"; Wait 300
    $start = Renders; Wait 5500; $blinks = (Renders) - $start
    $start = Renders; Wait 3000
    Check 'el cursor parpadea 5 s y para' ($blinks -ge 8 -and $blinks -le 12 -and (Renders) -eq $start) "$blinks renders, y luego $((Renders) - $start)"
    Measure-Rest 'con el foco'
    'memoria privada, con un terminal: {0:n0} MB' -f ((Get-Process -Id $app.Id).PrivateMemorySize64 / 1MB)
    Blur; Wait 1000
    Measure-Rest 'sin el foco'
}
