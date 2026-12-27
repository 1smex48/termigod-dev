# Tres sesiones a la vez en tres ramas; matar la app de golpe y volver a abrirla; y contestar a
# la que espera. Criterios 1 y 2 del hito 2, con `fake-agent`.
. "$PSScriptRoot/../reparto.ps1"
$prepare = {
    New-Project
    Set-Settings "[worktrees.prepare]`n'$project' = 'echo preparado> nuevo.txt'`n"
    New-Cast @{ claude = @'
title Claude
write \x1b[2J\x1b[HAgente de mentira\r\n
osc7501 state=idle
remember
sleep 1500
osc7501 state=working
write Trabajando\r\n
sleep 12000
osc7501 state=blocked:kind=permission
write \xc2\xbfSigo?\r\n
prompt
osc7501 state=done
write Hecho\r\n
prompt
exit 0
'@ }
}
$test = {
    foreach ($name in 'Arreglar el menú', 'Subir versiones', 'Escribir la portada') {
        New-Session $name $(if ($name -like 'Arreglar*') { $project })
    }
    Shot 'tres'
    $trees = @(Git-In $project worktree list --porcelain | Select-String '^branch ' | ForEach-Object { ("$_" -split '/', 3)[-1] })
    Check 'tres carpetas, cada una en su rama, y la del proyecto en la suya' ($trees.Count -eq 4 -and @($trees | Sort-Object -Unique).Count -eq 4) ($trees -join ', ')
    Check 'la orden de preparación, en las tres y no en la del proyecto' (@(Get-ChildItem "$dir/datos" -Recurse -Filter nuevo.txt).Count -eq 3 -and -not (Test-Path "$project/nuevo.txt"))
    Check 'tres agentes en marcha' ((Cast-Alive).Count -eq 3) (Cast-Alive).Count
    'memoria privada, con un terminal y tres sesiones: {0:n0} MB' -f ((Get-Process -Id $app.Id).PrivateMemorySize64 / 1MB)

    # Como si se colgara el equipo: nada de lo suyo se entera.
    Stop-Process -Id $app.Id -Force; [void]$app.WaitForExit(5000); Wait 1500
    Check 'al matar la app no queda ningún agente' ((Cast-Alive).Count -eq 0) (Cast-Alive).Count
    $first = Get-Content $log | Select-String '^mark name=open'
    $script:app = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput "$dir/out2.txt" -RedirectStandardError "$dir/err2.txt" `
        -ArgumentList '--perf-log', "`"$log`"", '--settings', "`"$settings`"", '--data', "`"$dir/datos`""
    [void]$app.Handle
    Wait-Window $app; Front; Wait 5000; Shot 'otra-vez'
    Check 'vuelven las tres' ((Cast-Alive).Count -eq 3) (Cast-Alive).Count
    $resumed = 3..5 | ForEach-Object { (Told 'claude' $_) -match ':opened:resumed:' }
    Check 'y cada una sigue su conversación' (@($resumed).Count -eq 3) @($resumed).Count
    "la primera vez, $first; con tres por reanudar, $(Get-Content $log | Select-String '^mark name=open')"

    Wait 11000; Shot 'esperan'
    Keys 'S+C+r'; Wait 900; Shot 'voy-a-una'; Keys 'ENTER'; Wait 1200
    Keys 'S+C+r'; Wait 900; Keys 'ENTER'; Wait 1200; Keys 'S+C+r'; Wait 900; Keys 'ENTER'; Wait 1500; Shot 'contestadas'
}
