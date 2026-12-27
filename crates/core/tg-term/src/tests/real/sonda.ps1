# El programa de los tests de Windows que comparan la consola con el núcleo. Lee
# una tecla y hace lo que diga:
#
#   w  borra la pantalla y escribe el siguiente texto, con WriteConsoleW
#   f  lo mismo, con WriteFile y la página de códigos 65001
#   #  escribe una almohadilla
#   l  escribe muchas líneas largas, sin prisa
#   r  deja en filas.txt lo que tiene la consola en la pantalla
#   m  nada
#
# Al empezar y después de cada una dice en el título el número de la vuelta,
# dónde está el cursor de la consola y qué tamaño tiene.
$ui = $Host.UI.RawUI
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
$escape = [string][char]27
$clear = $escape + '[H' + $escape + '[2J'
$newLine = [string][char]13 + [char]10
$texts = @([IO.File]::ReadAllLines('textos.txt') | ForEach-Object { $_.Replace('{n}', $newLine) })
$next = 0

function Get-NextText {
    $script:texts[$script:next++ % $script:texts.Count]
}

function Save-Rows {
    $size = $ui.BufferSize
    $all = New-Object Management.Automation.Host.Rectangle 0, 0, ($size.Width - 1), ($size.Height - 1)
    $cells = $ui.GetBufferContents($all)
    $rows = for ($y = 0; $y -lt $size.Height; $y++) {
        (-join $(for ($x = 0; $x -lt $size.Width; $x++) { $cells[$y, $x].Character })).TrimEnd()
    }
    [IO.File]::WriteAllLines('filas.txt', [string[]]$rows)
}

for ($step = 1; ; $step++) {
    $cursor = $ui.CursorPosition
    $size = $ui.BufferSize
    $report = $step, $cursor.X, $cursor.Y, $size.Width, $size.Height -join ' '
    $Host.UI.Write($escape + ']2;' + $report + [char]7)
    switch ($ui.ReadKey('NoEcho,IncludeKeyDown').Character) {
        'w' { $Host.UI.Write($clear); $Host.UI.Write((Get-NextText)) }
        'f' { $Host.UI.Write($clear); [Console]::Write((Get-NextText)) }
        '#' { $Host.UI.Write('#') }
        'l' {
            foreach ($line in 1..60) {
                $Host.UI.Write("$line " + 'x' * $line + $newLine)
                Start-Sleep -Milliseconds 5
            }
        }
        'r' { Save-Rows }
    }
}
