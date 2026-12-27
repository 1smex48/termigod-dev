# Que se note cuando una sesión necesita respuesta: el anillo de su panel, si se ve y no tiene el
# foco, y el aviso de Windows, si la ventana está detrás. El aviso se le pregunta a Windows, que lo
# apunta aunque esté puesto «No molestar»; si además sale en la pantalla hay que mirarlo.
. "$PSScriptRoot/../reparto.ps1"
$prepare = {
    New-Project
    New-Cast @{ claude = @'
osc7501 state=working
write Trabajando\r\n
sleep 6000
size
sleep 400
osc7501 state=blocked:kind=permission
write \xc2\xbfSigo?\r\n
prompt
osc7501 state=working
sleep 4000
size
sleep 400
osc7501 state=blocked:kind=question
write \xc2\xbfY ahora?\r\n
prompt
osc7501 state=done
prompt
exit 0
'@ }
}
# Los avisos que tiene Windows de la app, cada uno con sus textos. Una compilación sin versión, como
# la de estos guiones, no se presenta como la instalada (`src/alerts.rs`).
function Notices {
    $ask = @'
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
[Console]::OutputEncoding = [Text.Encoding]::UTF8
foreach ($one in [Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('TermigodApp.Development')) {
    ($one.Content.GetElementsByTagName('text') | ForEach-Object InnerText) -join ' | '
}
'@
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    @(& "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command $ask 2>&1 | ForEach-Object { "$_" })
}
# Espera a que el agente vaya a preguntar por vez `$count`: poco antes dice lo que mide su terminal.
function Wait-Question([int]$count) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (@((Told 'claude' 0) -match ':size:').Count -lt $count) {
        if ($watch.Elapsed.TotalSeconds -gt 30) { throw "el agente no llega a la pregunta $count" }
        Wait 30
    }
}
$test = {
    Check 'antes no hay ningún aviso' (@(Notices).Count -eq 0) (@(Notices) -join ' // ')
    New-Session 'Arreglar el menú' $project
    # El foco, a la barra: su panel se ve y no lo tiene.
    Keys 'A+S+LEFT'; Mouse 'm:900,700'; Wait 300; Shot 'sin-el-foco'
    Wait-Question 1
    Wait 300; foreach ($at in 1..4) { Shot "anillo-$at" }
    Wait 1200; Shot 'anillo-quieto'
    Check 'con la ventana delante no avisa' (@(Notices).Count -eq 0) (@(Notices) -join ' // ')
    Keys 'S+C+r'; Wait 700; Keys 'ENTER'; Wait 500; Shot 'contestada'
    Blur; Wait-Question 2; Wait 2500
    $seen = @(Notices)
    Check 'con la ventana detrás, uno' ($seen.Count -eq 1) ($seen -join ' // ')
    Front; Wait 1500
    Check 'al ir a ella, se quita' (@(Notices).Count -eq 0) (@(Notices) -join ' // ')
    Keys 'ENTER'; Wait 1200; Shot 'lista'
}
