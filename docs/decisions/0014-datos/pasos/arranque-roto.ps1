# Abrir con todo mal: la superficie guardada, un ajuste y el shell. Y arreglarlo sin cerrar.
$prepare = {
    New-Item -ItemType Directory -Force "$dir/datos/layouts" | Out-Null
    'esto no es una superficie' | Set-Content -Encoding utf8NoBOM "$dir/datos/layouts/surface.json"
    Set-Settings "[font]`nsize = 'mucho'`n" 'no-existe-este-shell'
}
$test = {
    Check 'sin shell no hay programa' (@(Kids).Count -eq 0); Shot 'todo-roto'
    Set-Settings; Wait 2500; Keys 'ENTER'; Wait 1800
    Text "Set-Content arreglado.txt arreglado`n"; Check 'al corregirlo, Intro lo abre' ((Wrote 'arreglado.txt') -ceq 'arreglado'); Shot 'arreglado'
    Check 'lo que no valía se guarda aparte' (Test-Path "$dir/datos/layouts/surface.json.bak")
}
