# Teclear, dividir, pestañas, superficies, acabar un programa, inundación y cambiar los
# ajustes con la app abierta. Lo que va a un archivo se comprueba aquí; lo demás, en las
# capturas.
$test = {
    Text "Set-Content pronto.txt pronto`n"
    Check 'teclear nada más abrir' ((Wrote 'pronto.txt') -ceq 'pronto')
    Text "Set-Content altgr.txt '@ # | [ ] { } \ €'`n"; Text "Set-Content acentos.txt 'áéíóú ÁÜ ñÑ çÇ ¿? ¡! ^ ¨ ºª'`n"
    Check 'AltGr' ((Wrote 'altgr.txt') -ceq '@ # | [ ] { } \ €') (Wrote 'altgr.txt')
    Check 'acentos y teclas muertas' ((Wrote 'acentos.txt') -ceq 'áéíóú ÁÜ ñÑ çÇ ¿? ¡! ^ ¨ ºª') (Wrote 'acentos.txt')

    Keys 'S+C+d'; Wait 1800; Text "Set-Content derecha.txt `$pid`n"
    Keys 'S+C+a'; Wait 1800; Text "Set-Content abajo.txt `$pid`n"
    Check 'dividir a la derecha y abajo' ((Wrote 'derecha.txt') -and (Wrote 'abajo.txt') -and (Wrote 'derecha.txt') -ne (Wrote 'abajo.txt') -and @(Kids).Count -eq 3); Shot 'dividido'
    Keys 'S+C+t'; Wait 1800; Shot 'pestana'
    Keys 'S+C+PGUP'; Wait 400; Text "Set-Content anterior.txt `$pid`n"
    Check 'pestaña anterior' ((Wrote 'anterior.txt') -ceq (Wrote 'abajo.txt'))
    foreach ($surface in 'F2 editor', 'F3 agentes', 'F1 terminal') { $key, $name = $surface -split ' '; Keys "S+C+$key"; Wait 600; Shot $name }

    # Una tecla apretada abre una sola pestaña y cierra una sola.
    $before = @(Kids).Count; Keys 'S+C+t*25'; Wait 1500; Check 'apretar abre una' (@(Kids).Count -eq $before + 1)
    Keys 'S+C+w*25'; Wait 900; Check 'apretar cierra una' (@(Kids).Count -eq $before)
    while (@(Kids).Count -gt 1) { Keys 'S+C+w'; Wait 700 }

    # `exit` en uno de dos: se cierra y el foco vuelve. En el único: se queda, e Intro abre otro.
    Text "Set-Content uno.txt `$pid`n"; Keys 'S+C+d'; Wait 2600; Text "exit`n"; Wait 1000; Text "Set-Content vuelve.txt `$pid`n"
    Check 'al salir de uno, el foco vuelve al otro' ((Wrote 'vuelve.txt') -ceq (Wrote 'uno.txt'))
    Text "exit 3`n"; Wait 900; Check 'con el único, no queda programa' (@(Kids).Count -eq 0); Shot 'exit-3'
    Keys 'ENTER'; Wait 1800; Text "Set-Content reabierto.txt `$pid`n"
    Check 'Intro abre otro' ((Wrote 'reabierto.txt') -and (Wrote 'reabierto.txt') -ne (Wrote 'uno.txt'))

    # 100.000 líneas mientras cambian los ajustes.
    Text "1..100000 | % { `"linea `$_ `" + 'x' * 60 }; Set-Content fin.txt fin`n"; Wait 500
    Set-Settings "[font]`nsize = 20`n[appearance]`ntheme = 'light'`n"; Wait 1500; Shot 'claro-20'
    Set-Settings "[font]`nsize = 'mucho'`n[keybindings]`n'ctrl+shift+t' = 'no.existe'`n"; Wait 2300; Shot 'ajustes-mal'
    Set-Settings "[keybindings]`n'ctrl+shift+d' = false`n"; Wait 2300
    $deadline = (Get-Date).AddSeconds(60); while (-not (Wrote 'fin.txt') -and (Get-Date) -lt $deadline) { }
    Check 'la inundación acaba' ((Wrote 'fin.txt') -ceq 'fin')
    Keys 'S+C+d'; Wait 1200; Check 'un atajo quitado no hace nada en la app' (@(Kids).Count -eq 1); Keys 'ESC'
    Set-Settings; Wait 2300
    # Se cierra con dos terminales y un programa que no acaba solo.
    Keys 'S+C+t'; Wait 1800; Text "ping -t 127.0.0.1`n"; Wait 1500; Shot 'cerrar-con-ping'
}
