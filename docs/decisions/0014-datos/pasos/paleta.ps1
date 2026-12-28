# La paleta de acciones y el movimiento de los paneles. Usa el portapapeles del usuario y se
# lo devuelve (`Use-Clipboard`). Las coordenadas son de la misma ventana que en `raton`.
$prepare = { Set-OldLayout }
$test = {
    function Pid-Here([string]$name) { Text "Set-Content $name.txt `$pid`n"; Wrote "$name.txt" }
    $first = Pid-Here 'primero'

    # Buscar sin acentos y en otro orden, y elegir con el Intro apretado: no le llega a nadie.
    Keys 'S+C+p'; Wait 500; Shot 'abierta'
    Text 'derecha div'; Wait 300; Shot 'buscando'
    Keys 'ENTER*25'; Wait 1800; Shot 'dividido'
    Check 'elegir «Dividir a la derecha» abre uno' (@(Kids).Count -eq 2) "$(@(Kids).Count)"
    $second = Pid-Here 'segundo'
    Check 'el nuevo tiene el foco, y no le ha caído ningún Intro' ($second -and $second -ne $first)

    # Escape la cierra a la primera, y el foco vuelve a donde estaba.
    Keys 'S+C+p'; Wait 300; Text 'pestaña'; Wait 300; Shot 'con-ene'; Keys 'ESC'; Wait 300
    Check 'tras Escape, el foco vuelve' ((Pid-Here 'vuelve') -ceq $second)

    # Con flechas y sin buscar.
    Keys 'S+C+p'; Wait 300; Text 'izquierda'; Wait 200; Keys 'ENTER'; Wait 400
    Check 'ir al panel de la izquierda' ((Pid-Here 'izquierda') -ceq $first)

    # Con un programa que no para de escribir debajo.
    Text "1..200000 | % { `"linea `$_`" }`n"; Wait 600
    Keys 'S+C+p'; Wait 300; Keys 'DOWN DOWN DOWN UP'; Wait 200; Shot 'con-salida'; Text 'cerrar'; Wait 200; Keys 'ENTER'; Wait 250; Shot 'yendose'; Wait 900
    Check 'cerrar el panel con el programa en marcha' (@(Kids).Count -eq 1)
    Check 'el foco pasa al que queda' ((Pid-Here 'queda') -ceq $second)

    # Copiar y pegar desde ella.
    Use-Clipboard {
        $clip = [System.Windows.Forms.Clipboard]
        Text "clear; `"una linea`"`n"; Wait 500
        Keys 'S+C+p'; Wait 300; Text 'copiar'; Wait 200; Shot 'copiar-sin-nada'; Keys 'ESC'; Wait 300
        Mouse 'm:330,95 w:600 ccc'; $clip::Clear()
        Keys 'S+C+p'; Wait 300; Text 'copiar'; Wait 200; Keys 'ENTER'; Wait 400
        Check 'copiar desde la paleta' ($clip::GetText() -ceq 'una linea') $clip::GetText().Length
        $clip::SetText('Set-Content pegado.txt pegado'); Keys 'S+C+p'; Wait 300; Text 'pegar'; Wait 200; Keys 'ENTER'; Wait 400; Keys 'ENTER'
        Check 'pegar desde la paleta' ((Wrote 'pegado.txt') -ceq 'pegado')
    }

    # En los dos modos, con el ratón en otra fila. Y abierta y quieta no pinta nada.
    foreach ($theme in 'light', 'dark') {
        Set-Settings "[appearance]`ntheme = '$theme'`n"; Wait 2300
        Keys 'S+C+p'; Wait 400; Mouse 'm:809,300 w:100 m:810,301 w:300'; Shot $theme
        if ($theme -eq 'dark') { Wait 6000; $before = Renders; Wait 5000; Check 'abierta y quieta, renders en 5 s' ((Renders) -eq $before) ((Renders) - $before) }
        Mouse 'm:100,900 c'; Wait 400
    }
    Check 'un clic fuera la cierra, y no hace nada más' ((Pid-Here 'fuera') -ceq $second)
}
