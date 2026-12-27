# La primera vez: el selector de pantalla principal, con el teclado; que debajo no arranca nada;
# cerrar sin elegir; y que después de elegir no vuelve a salir.
$prepare = { Remove-Item "$dir/datos/layouts/main-surface.json" }
$chosen = "$dir/datos/layouts/main-surface.json"
function Open-Again {
    $script:app = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput "$dir/out2.txt" -RedirectStandardError "$dir/err2.txt" `
        -ArgumentList '--perf-log', "`"$log`"", '--settings', "`"$settings`"", '--data', "`"$dir/datos`""
    [void]$app.Handle; Wait-Window $app; Front; Wait 1500
}
$test = {
    Shot 'selector'
    Check 'debajo no hay ningún programa' (@(Kids).Count -eq 0) @(Kids).Count
    Keys 'RIGHT'; Wait 400; Shot 'los-agentes'
    [void]$app.CloseMainWindow(); [void]$app.WaitForExit(5000)
    Check 'se cierra sin elegir' ($app.HasExited -and -not (Test-Path $chosen))

    Open-Again
    Check 'vuelve a salir' (@(Kids).Count -eq 0)
    Set-Settings "[appearance]`ntheme = 'light'`n"; Wait 1500; Shot 'claro'; Set-Settings; Wait 1500
    Keys 'RIGHT ENTER'; Wait 2500; Shot 'elegido'
    Check 'arranca el terminal' (@(Kids).Count -eq 1) @(Kids).Count
    Check 'y queda apuntado' ((Test-Path $chosen) -and (Get-Content -Raw $chosen) -match 'agents-first')
    Keys 'S+C+p'; Wait 400; Text 'delante'; Wait 400; Shot 'paleta'; Keys 'ESC'; Wait 300
    [void]$app.CloseMainWindow(); [void]$app.WaitForExit(8000)

    Open-Again
    Check 'ya no pregunta' (@(Kids).Count -eq 1) @(Kids).Count
    Shot 'otra-vez'
}
