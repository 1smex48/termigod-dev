# Quitarle el foco a la app y devolvérselo, con un programa que lo pide (Vim).
$test = {
    Text "Set-Content filas.txt (1..60); & 'C:/Program Files/Git/usr/bin/vim.exe' -u NONE -i NONE -N -c 'au FocusGained * call writefile([`"vuelve`"], `"foco.txt`", `"a`")' -c 'au FocusLost * call writefile([`"se va`"], `"foco.txt`", `"a`")' filas.txt`n"; Wait 1500
    Blur; Wait 500; Shot 'sin-foco'; Front; Wait 500
    Check 'Vim sabe que pierde y recupera el foco' ((Wrote 'foco.txt') -replace "`r?`n", ',' -ceq 'se va,vuelve') ((Wrote 'foco.txt') -replace "`r?`n", ',')
    Text ":q!`n"; Wait 500
}
