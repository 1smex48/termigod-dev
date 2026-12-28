# Ratón, barra, selección, portapapeles, enlaces y programas que piden el ratón. Usa el
# portapapeles del usuario y se lo devuelve (`Use-Clipboard`). Las coordenadas son de la
# ventana de serie con la escala 1,25 y la disposición de antes: terminal de 298 a 1128.
$prepare = { Set-OldLayout }
$test = {
    Use-Clipboard {
        $clip = [System.Windows.Forms.Clipboard]
        Text "1..300 | % { `"linea `$_`" }`n"; Wait 900
        Check 'puntero sobre el texto' ((Mouse 'm:700,500 w:60 m:701,500 w:60 m:702,501 w:60 p') -eq 'texto')
        Mouse 'r:3'; Wait 150; Shot 'rueda-3'; Wait 2500
        Check 'puntero sobre la barra' ((Mouse 'm:1119,500 w:60 m:1119,501 w:60 m:1119,502 w:60 p') -eq 'flecha')
        Check 'puntero sobre el borde' ((Mouse 'm:1127,500 w:60 m:1127,501 w:60 m:1127,502 w:60 p') -eq 'horizontal')
        Mouse 'm:1119,1000 w:200 d m:1119,800 m:1100,500 m:1060,300 w:100 u'; Wait 200; Shot 'barra-arrastrada'
        Text 'x'; Wait 250; Shot 'teclear-baja'; Keys 'BACK'

        Mouse 'm:312,304 w:600 d m:360,340 m:370,410 w:80 u'; Shot 'seleccion'
        Mouse 'm:325,500 w:600 cc'; $clip::Clear(); Keys 'S+C+c'; Wait 300; Check 'dos clics copian la palabra' ($clip::GetText() -ceq 'linea')
        Mouse 'm:325,500 w:600 ccc'; $clip::Clear(); Keys 'S+C+c'; Wait 300; Check 'tres clics copian la línea' ($clip::GetText() -cmatch '^linea \d+$')
        Mouse 'm:600,600 w:700 d m:600,300 o:600,-30 w:900 u'; $clip::Clear(); Keys 'C+c'; Wait 400
        $lines = @($clip::GetText() -split "`n").Count; Check 'arrastrar por encima de la ventana sigue subiendo' ($lines -gt 40) "$lines líneas"

        $clip::SetText("Set-Content pegado.txt 'áñ€ 😀'`r`nAdd-Content pegado.txt 'segunda'"); Keys 'C+v'; Wait 500; Keys 'ENTER'; Wait 500
        Check 'pegar dos líneas de otro programa' ((Wrote 'pegado.txt') -replace "`r" -ceq "áñ€ 😀`nsegunda")

        # Ctrl+C copia si hay algo seleccionado, aunque se quede apretada; y si no, interrumpe.
        Text "ping -t 127.0.0.1`n"; Wait 2200
        Mouse 'm:325,300 w:600 ccc'; $clip::Clear(); Keys 'C+c*25'; Wait 1000
        Check 'Ctrl+C con selección copia y no interrumpe' ($clip::ContainsText() -and @(Get-Process PING -ErrorAction SilentlyContinue).Count -eq 1)
        Keys 'C+c'; Wait 800; Check 'Ctrl+C sin selección interrumpe' (@(Get-Process PING -ErrorAction SilentlyContinue).Count -eq 0)
    }

    # Un enlace. No se abre: abriría el navegador del usuario.
    Text "clear; `"``e]8;;https://example.invalid/pagina``e\un enlace``e]8;;``e\ y mas`"`n"; Wait 700
    Check 'puntero sobre un enlace' ((Mouse 'm:340,95 w:60 m:341,95 w:60 m:342,95 w:300 p') -eq 'texto')
    Check 'con Ctrl' ((Mouse 'C+ w:100 m:343,95 w:200 m:344,95 w:300 s:enlace p -') -contains 'mano'); Mouse 'm:700,600'

    # El Vim y el less de Git para Windows, sin leer ni escribir nada del usuario.
    $vim = "& 'C:/Program Files/Git/usr/bin/vim.exe' -u NONE -i NONE -N -c 'set mouse=a nu' filas.txt"
    Text "1..400 | % { `"fila `$_`" } > filas.txt; $vim`n"; Wait 1500
    Mouse 'm:700,500 r:-3'; Wait 300; Shot 'vim-rueda'
    Mouse 'm:420,300 w:600 d m:420,340 m:460,400 w:80 u'; Wait 300; Shot 'vim-arrastrar'
    Mouse 'S+ m:420,300 w:600 d m:420,340 m:460,400 w:80 u -'; Wait 300; Shot 'vim-con-mayus'
    Keys 'ESC'; Text ":q!`n"; Wait 600
    Text "& 'C:/Program Files/Git/usr/bin/less.exe' filas.txt`n"; Wait 800; Mouse 'm:700,500 r:-3'; Wait 300; Shot 'less-rueda'; Text 'q'; Wait 400

    # El borde del panel y la pestaña del terminal, con el programa escribiendo.
    Text "1..200000 | % { `"texto `$_`" }`n"; Wait 500
    Mouse 'm:1129,600 d m:1100,600 m:900,600 m:800,600 w:100 u'; Wait 300; Shot 'borde'
    Mouse 'm:320,58 d m:340,70 m:700,300 m:1200,600 w:200 u'; Wait 400; Shot 'pestana-movida'
    Keys 'C+c'; Wait 700; Text "Set-Content movido.txt movido`n"; Check 'tras mover la pestaña, se sigue tecleando en ella' ((Wrote 'movido.txt') -ceq 'movido')
}
