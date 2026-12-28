# El rótulo de una sesión, con el teclado y con el ratón, y lo que sale encima de lo demás.
. "$PSScriptRoot/../reparto.ps1"
$prepare = {
    New-Project
    New-Cast @{ claude = "osc7501 state=done`nwrite Listo\r\n`nprompt`nexit 0" }
}
$test = {
    New-Session 'Arreglar el menú' $project
    Mouse 'm:900,600'; Wait 300
    Keys 'A+S+LEFT'; Wait 1300; Shot 'teclado'
    Mouse 'm:900,600'; Wait 500; Shot 'raton-sin-moverse'
    Mouse 'm:900,700'; Wait 500; Shot 'raton-movido'
    Mouse 'm:100,190'; Wait 1500; Shot 'raton-encima'
    Mouse 'm:900,700'; Wait 700; Shot 'raton-fuera'
    Mouse 'm:308,98'; Wait 1300; Shot 'boton-nueva'
    Mouse 'm:304,178 w:200 c'; Wait 700; Shot 'menu'
    Keys 'ESC'; Wait 500
    Mouse 'm:614,58'; Wait 1300; Shot 'cerrar-pestana'
    Mouse 'm:900,700'; Wait 300; Keys 'S+C+n'; Wait 1200; Shot 'cuadro'
    Keys 'ESC'; Wait 500; Shot 'al-final'
}
