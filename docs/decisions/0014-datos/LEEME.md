# Probar `termigod` en una ventana de verdad

Guiones para repetir las pruebas de la nota [0014](../0014-tg-app.md): abren la app con ajustes y carpetas propios, le inyectan teclado y ratón, y comprueban lo que pasa. Solo en Windows, con la distribución española del teclado y PowerShell 7. No los lanza ni `cargo xtask check` ni el CI.

```powershell
cargo build -p tg-app --release
pwsh docs/decisions/0014-datos/guion.ps1 -Steps terminales
```

| Pasos | Qué prueban | Tarda |
|---|---|---|
| `terminales` | Teclear, dividir, pestañas, superficies, acabar un programa, 100.000 líneas mientras cambian los ajustes | 70 s |
| `raton` | Rueda, barra, selección, copiar y pegar, enlaces, Vim y less, mover el borde y la pestaña | 45 s |
| `paleta` | La paleta de acciones: buscar, elegir, el foco, copiar y pegar, y los dos modos | 50 s |
| `foco` | Que un programa sabe si la ventana tiene el foco | 10 s |
| `arranque-roto` | Abrir con los ajustes, el shell y la superficie mal, y corregirlo sin cerrar | 15 s |
| `reposo` | Ocho ventanas de 10 s sin ningún render, con el foco y sin él, como pide `docs/identidad-visual.md` | 4 min |
| `selector` | La primera vez: elegir la pantalla principal, cerrar sin elegir y que no vuelva a salir | 25 s |
| `sesiones` | Tres sesiones a la vez en tres ramas, matar la app y volver a abrirla, y contestar a las que esperan | 50 s |
| `sesion-trabajando` | Los renders y la CPU con una sesión trabajando que no escribe nada, y cerrar con ella en marcha | 110 s |
| `avisos` | El anillo del panel que espera y el aviso de Windows, preguntándole a él | 30 s |
| `rotulo` | Lo que sale al llegar a una sesión con el teclado o con el ratón, su menú y el cuadro de crear otra | 25 s |

Acaba con 0 si todo sale bien, con 1 si algo falla y con 3 si no ha empezado. Lo que no se puede comprobar solo queda en las capturas, en `target/ventana/<pasos>/`, junto a `perf.log`.

**Antes de lanzarlos:**

- Le quitan el foco a lo que haya delante, así que solo empiezan si nadie ha tocado la máquina en cinco minutos, y se paran si la ventana deja de estar delante. No toques nada mientras.
- `raton` y `paleta` usan el portapapeles. Al acabar devuelven el texto, el HTML y el RTF que hubiera; otros formatos se pierden.
- `raton` y `foco` usan el Vim y el less de Git para Windows, sin leer ni escribir la configuración de nadie.
- Las coordenadas de `raton` y de `paleta` son las de la ventana de serie con la escala 1,25 y la disposición de fábrica de antes del 2026-12-27, que esos dos dejan guardada antes de abrir (`Set-OldLayout`). Los demás se abren con la de fábrica.
- Todos se abren con la pantalla principal ya elegida, para que no salga el selector. `selector` es la excepción.

Los cuatro últimos usan `fake-agent` en el lugar de los agentes (`reparto.ps1`), con un repositorio propio y sin ninguna cuenta. Lo tiene que haber compilado antes algún test, como los de `tg-app`. Sus programas van en `termigod-reparto-…`, en la carpeta temporal, y los quita el guion siguiente.

**Lo que no prueban:** un teclado y un ratón físicos, otras escalas, dos monitores, lo que tarda una tecla en verse y la CPU en reposo. Lo último es del paquete P28.

`teclas.ps1` es `spikes/s1-gpui-kit/tools/teclado.ps1` con dos cosas más; los guiones usan también `ventana.ps1` y `shot.ps1` de esa carpeta.
